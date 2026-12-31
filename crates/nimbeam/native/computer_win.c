#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <initguid.h>
#include <appmodel.h>
#include <dwmapi.h>
#include <propkey.h>
#include <propvarutil.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <stdint.h>
#include <stdlib.h>
#include <wchar.h>

DEFINE_GUID(APPS, 0x1e87508d, 0x89c2, 0x42f0, 0x8a, 0x7e, 0x64, 0x5a, 0x0f, 0x50, 0xca, 0x58);
DEFINE_GUID(ITEMS, 0x94f60519, 0x2850, 0x4924, 0xaa, 0x5a, 0xd1, 0x5e, 0x84, 0x86, 0x80, 0x39);

// The place of a window: its process, itself if that process also holds windows of others, the
// identifier in the start menu if that names the application, or nothing, and the path of the program or nothing.
typedef void (*Add)(void *data, uint32_t pid, uint64_t window, const WCHAR *id, const WCHAR *path);
typedef struct { Add add; void *data; } List;

enum { TEXT = 32768 };

static BOOL CALLBACK add_window(HWND window, LPARAM param) {
    List *list = (List *)param;
    WCHAR kind[64] = L"", id[512] = L"", *path;
    DWORD pid = 0, hidden = 0, size = TEXT;
    if (!IsWindowVisible(window) || !GetWindowTextLengthW(window)) return TRUE;
    if (GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) return TRUE;
    DwmGetWindowAttribute(window, DWMWA_CLOAKED, &hidden, sizeof(hidden));
    GetClassNameW(window, kind, 64);
    if (!wcscmp(kind, L"Progman") || !wcscmp(kind, L"ConsoleWindowClass")) return TRUE;
    // The windows of other desktops are hidden by the shell, and so are sleeping packaged applications.
    if (hidden && (hidden != DWM_CLOAKED_SHELL || !wcscmp(kind, L"ApplicationFrameWindow") ||
                   !wcscmp(kind, L"Windows.UI.Core.CoreWindow"))) return TRUE;
    GetWindowThreadProcessId(window, &pid);
    if (!wcscmp(kind, L"ApplicationFrameWindow")) {
        IPropertyStore *store;
        PROPVARIANT value;
        if (FAILED(SHGetPropertyStoreForWindow(window, &IID_IPropertyStore, (void **)&store))) return TRUE;
        PropVariantInit(&value);
        if (SUCCEEDED(IPropertyStore_GetValue(store, &PKEY_AppUserModel_ID, &value)) && value.vt == VT_LPWSTR)
            list->add(list->data, pid, (uint64_t)(uintptr_t)window, value.pwszVal, L"");
        PropVariantClear(&value);
        IPropertyStore_Release(store);
        return TRUE;
    }
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!process) return TRUE;
    path = malloc(TEXT * sizeof(WCHAR));
    if (path && QueryFullProcessImageNameW(process, 0, path, &size)) {
        UINT32 length = 512;
        const WCHAR *file = wcsrchr(path, L'\\');
        // The process of the file manager also holds the taskbar.
        int files = file && !_wcsicmp(file, L"\\explorer.exe");
        if (files) wcscpy(id, L"Microsoft.Windows.Explorer");
        else if (GetApplicationUserModelId(process, &length, id)) id[0] = 0;
        list->add(list->data, pid, files ? (uint64_t)(uintptr_t)window : 0, id, path);
    }
    free(path);
    CloseHandle(process);
    return TRUE;
}

static int start(HRESULT *init) {
    *init = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    return SUCCEEDED(*init) || *init == RPC_E_CHANGED_MODE;
}

// Tells the windows of all applications, the front one first.
void nimbeam_windows(Add add, void *data) {
    HRESULT init;
    if (!start(&init)) return;
    List list = {add, data};
    EnumWindows(add_window, (LPARAM)&list);
    if (SUCCEEDED(init)) CoUninitialize();
}

// Tells the applications of the start menu: the name, the identifier and the program or nothing.
void nimbeam_installed(void (*add)(void *data, const WCHAR *name, const WCHAR *id, const WCHAR *path), void *data) {
    HRESULT init;
    if (!start(&init)) return;
    IShellItem *folder = NULL, *item;
    IEnumShellItems *items = NULL;
    if (SUCCEEDED(SHGetKnownFolderItem(&APPS, KF_FLAG_DEFAULT, NULL, &IID_IShellItem, (void **)&folder)) &&
        SUCCEEDED(IShellItem_BindToHandler(folder, NULL, &ITEMS, &IID_IEnumShellItems, (void **)&items))) {
        while (IEnumShellItems_Next(items, 1, &item, NULL) == S_OK) {
            LPWSTR name = NULL, id = NULL, path = NULL;
            IShellItem2 *more = NULL;
            IShellItem_GetDisplayName(item, SIGDN_NORMALDISPLAY, &name);
            IShellItem_GetDisplayName(item, SIGDN_PARENTRELATIVEPARSING, &id);
            if (SUCCEEDED(IShellItem_QueryInterface(item, &IID_IShellItem2, (void **)&more))) {
                IShellItem2_GetString(more, &PKEY_Link_TargetParsingPath, &path);
                IShellItem2_Release(more);
            }
            if (name && id) add(data, name, id, path ? path : L"");
            CoTaskMemFree(name);
            CoTaskMemFree(id);
            CoTaskMemFree(path);
            IShellItem_Release(item);
        }
    }
    if (items) IEnumShellItems_Release(items);
    if (folder) IShellItem_Release(folder);
    if (SUCCEEDED(init)) CoUninitialize();
}

// Copies the name under which the shell shows an item. Answers 0 for none.
int32_t nimbeam_shell_name(const WCHAR *what, WCHAR *out, uint32_t length) {
    HRESULT init;
    int32_t ok = 0;
    LPWSTR name = NULL;
    IShellItem *item;
    if (!start(&init)) return 0;
    if (SUCCEEDED(SHCreateItemFromParsingName(what, NULL, &IID_IShellItem, (void **)&item))) {
        if (SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_NORMALDISPLAY, &name)) && wcslen(name) < length) {
            wcscpy(out, name);
            ok = 1;
        }
        CoTaskMemFree(name);
        IShellItem_Release(item);
    }
    if (SUCCEEDED(init)) CoUninitialize();
    return ok;
}

// Copies the name that a program gives itself. Answers 0 for none.
int32_t nimbeam_program_name(const WCHAR *path, WCHAR *out, uint32_t length) {
    DWORD handle, size = GetFileVersionInfoSizeW(path, &handle);
    void *info = size ? malloc(size) : NULL;
    struct { WORD language, page; } *first;
    UINT bytes = 0, characters = 0;
    WCHAR key[64], *name;
    int32_t ok = 0;
    if (info && GetFileVersionInfoW(path, 0, size, info) &&
        VerQueryValueW(info, L"\\VarFileInfo\\Translation", (void **)&first, &bytes) && bytes >= sizeof(*first)) {
        swprintf(key, 64, L"\\StringFileInfo\\%04x%04x\\FileDescription", first->language, first->page);
        if (VerQueryValueW(info, key, (void **)&name, &characters) && characters > 1 && characters <= length) {
            wmemcpy(out, name, characters);
            out[characters - 1] = 0;
            ok = 1;
        }
    }
    free(info);
    return ok;
}

// Whether Windows lists this program as a browser.
int32_t nimbeam_is_browser(const WCHAR *path) {
    HKEY roots[] = {HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER};
    WCHAR name[256], key[400], command[1024];
    for (int i = 0; i < 2; i++) {
        HKEY list;
        if (RegOpenKeyExW(roots[i], L"SOFTWARE\\Clients\\StartMenuInternet", 0, KEY_READ, &list)) continue;
        int found = 0;
        for (DWORD at = 0, length = 256; !found && !RegEnumKeyExW(list, at, name, &length, NULL, NULL, NULL, NULL); at++, length = 256) {
            DWORD size = sizeof(command);
            swprintf(key, 400, L"%ls\\shell\\open\\command", name);
            if (RegGetValueW(list, key, NULL, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, NULL, command, &size)) continue;
            const WCHAR *program = command + (command[0] == L'"');
            size_t n = wcslen(path);
            found = !_wcsnicmp(program, path, n) && (!program[n] || program[n] == L'"' || program[n] == L' ');
        }
        RegCloseKey(list);
        if (found) return 1;
    }
    return 0;
}

// Opens an application behind the window in front.
int32_t nimbeam_open_app(const WCHAR *what) {
    HRESULT init;
    if (!start(&init)) return 0;
    SHELLEXECUTEINFOW info = {
        .cbSize = sizeof(info),
        .fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        .lpFile = what,
        .nShow = SW_SHOWNOACTIVATE
    };
    BOOL ok = ShellExecuteExW(&info);
    if (SUCCEEDED(init)) CoUninitialize();
    return ok;
}

// Copies the name of a menu item without the marks of keys, shortcuts and dots at the end.
static size_t plain_name(const WCHAR *from, WCHAR *out, size_t length) {
    size_t n = 0;
    for (; *from && *from != L'\t' && n + 1 < length; from++) {
        if (*from == L'&' && from[1] != L'&') continue;
        if (*from == L'&') from++;
        out[n++] = *from;
    }
    while (n && (out[n - 1] == L'.' || out[n - 1] == 0x2026 || out[n - 1] == L' ')) n--;
    out[n] = 0;
    return n;
}

// Chooses from the menu bar of a window without opening it. The path holds the names one after the
// other. Answers 0 when done, 1 without a menu bar, 2 for an unknown name, 3 for one that is off,
// and 4 when the window does not take it. For an unknown name it writes those there are.
int32_t nimbeam_menu(uint64_t handle, const WCHAR *path, WCHAR *out, uint32_t length) {
    HWND window = (HWND)(uintptr_t)handle;
    HMENU menu = GetMenu(window);
    DWORD_PTR told;
    WCHAR title[256], name[256], wanted[256];
    if (!menu) return 1;
    if (!SendMessageTimeoutW(window, WM_INITMENU, (WPARAM)menu, 0, SMTO_ABORTIFHUNG, 2000, &told)) return 4;
    for (;;) {
        int count = GetMenuItemCount(menu), at = 0;
        size_t used = 0;
        MENUITEMINFOW item = {.cbSize = sizeof(item), .fMask = MIIM_ID | MIIM_STATE | MIIM_SUBMENU};
        plain_name(path, wanted, 256);
        for (out[0] = 0; at < count; at++) {
            size_t n = GetMenuStringW(menu, at, title, 256, MF_BYPOSITION) ? plain_name(title, name, 256) : 0;
            if (!n) continue;
            if (!_wcsicmp(name, wanted)) break;
            if (used + n + 3 > length) continue;
            used += swprintf(out + used, length - used, used ? L", %ls" : L"%ls", name);
        }
        if (at >= count || !GetMenuItemInfoW(menu, at, TRUE, &item)) return 2;
        if (item.fState & MFS_DISABLED) return 3;
        path += wcslen(path) + 1;
        if (!item.hSubMenu && !*path) {
            MENUINFO info = {.cbSize = sizeof(info), .fMask = MIM_STYLE};
            BOOL by_place = GetMenuInfo(menu, &info) && info.dwStyle & MNS_NOTIFYBYPOS;
            BOOL sent = by_place ? PostMessageW(window, WM_MENUCOMMAND, at, (LPARAM)menu)
                                 : PostMessageW(window, WM_COMMAND, item.wID, 0);
            return sent ? 0 : 4;
        }
        if (!item.hSubMenu) return out[0] = 0, 2;
        // The program fills a menu and turns its commands on and off when it is about to open.
        menu = item.hSubMenu;
        if (!SendMessageTimeoutW(window, WM_INITMENUPOPUP, (WPARAM)menu, at, SMTO_ABORTIFHUNG, 2000, &told)) return 4;
    }
}
