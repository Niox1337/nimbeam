#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shellapi.h>
#include <objbase.h>
#include <stdint.h>
#include <limits.h>

int32_t nimbeam_open_document(const uint8_t *bytes, uint64_t len) {
    WCHAR path[32768];
    if (len > INT_MAX) return 0;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)bytes, (int)len, path, 32767);
    if (!n) return 0;
    path[n] = 0;
    DWORD attrs = GetFileAttributesW(path);
    if (attrs == INVALID_FILE_ATTRIBUTES || (attrs & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) return 0;

    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) return 0;
    SHELLEXECUTEINFOW info = {
        .cbSize = sizeof(info),
        .fMask = SEE_MASK_ASYNCOK | SEE_MASK_FLAG_NO_UI,
        .lpVerb = L"open",
        .lpFile = path,
        .nShow = SW_SHOWNORMAL
    };
    BOOL ok = ShellExecuteExW(&info);
    if (SUCCEEDED(hr)) CoUninitialize();
    return ok;
}
