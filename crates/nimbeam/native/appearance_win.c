// Reads whether Windows shows dark app windows and asks for less motion.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdint.h>

// The window procedure already wakes the app after a change, so there is no descriptor.
int32_t nimbeam_appearance_fd(void) {
    return -1;
}

// 1 when app windows are dark.
uint32_t nimbeam_dark(void) {
    DWORD light = 1, size = sizeof light;
    RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        L"AppsUseLightTheme", RRF_RT_REG_DWORD, NULL, &light, &size);
    return light == 0;
}

// 1 when the user turned animations off.
uint32_t nimbeam_still(void) {
    BOOL moves = TRUE;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &moves, 0);
    return !moves;
}

typedef struct { uint8_t *bytes; size_t used, cap; } FamilyList;

static int CALLBACK family_name(const LOGFONTW *font, const TEXTMETRICW *metrics, DWORD type, LPARAM data) {
    (void)metrics;
    (void)type;
    FamilyList *list = (FamilyList *)data;
    if (font->lfFaceName[0] == '@') return 1;
    int n = WideCharToMultiByte(CP_UTF8, 0, font->lfFaceName, -1, (char *)list->bytes + list->used,
        (int)(list->cap - list->used), NULL, NULL);
    if (n > 0) {
        list->used += n;
        list->bytes[list->used - 1] = '\n';
    }
    return list->used < list->cap;
}

uint64_t nimbeam_font_families(uint8_t *out, size_t cap) {
    FamilyList list = {out, 0, cap};
    HMODULE gdi = LoadLibraryW(L"gdi32.dll");
    if (!gdi || !cap) return 0;
    typedef int (WINAPI *Enumerate)(HDC, LPLOGFONTW, FONTENUMPROCW, LPARAM, DWORD);
    Enumerate enumerate = (Enumerate)GetProcAddress(gdi, "EnumFontFamiliesExW");
    HDC dc = GetDC(NULL);
    LOGFONTW filter = {0};
    filter.lfCharSet = DEFAULT_CHARSET;
    if (dc && enumerate) enumerate(dc, &filter, family_name, (LPARAM)&list, 0);
    if (dc) ReleaseDC(NULL, dc);
    FreeLibrary(gdi);
    return list.used;
}
