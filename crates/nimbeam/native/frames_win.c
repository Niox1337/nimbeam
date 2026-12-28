#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <initguid.h>
#include <shobjidl.h>
#include <stdint.h>

// Draws the frame that Explorer shows for a video as RGBA, at most w by h pixels.
int32_t nimbeam_frame(const char *name, int32_t *w, int32_t *h, uint8_t *out) {
    WCHAR path[32768];
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, name, -1, path, 32768)) return 0;
    for (WCHAR *c = path; *c; c++) if (*c == '/') *c = '\\';
    HRESULT init = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (FAILED(init) && init != RPC_E_CHANGED_MODE) return 0;
    IShellItemImageFactory *item = NULL;
    HBITMAP bitmap = NULL;
    HDC screen = NULL;
    BITMAP info;
    SIZE room = {*w, *h};
    int32_t ok = 0;
    if (FAILED(SHCreateItemFromParsingName(path, NULL, &IID_IShellItemImageFactory, (void **)&item)) ||
        FAILED(IShellItemImageFactory_GetImage(item, room, SIIGBF_THUMBNAILONLY, &bitmap)) ||
        !GetObjectW(bitmap, sizeof(info), &info) || info.bmWidth <= 0 || info.bmHeight <= 0 ||
        info.bmWidth > *w || info.bmHeight > *h || !(screen = GetDC(NULL))) goto done;
    BITMAPINFO rows = {.bmiHeader = {.biSize = sizeof(BITMAPINFOHEADER), .biWidth = info.bmWidth,
                                     .biHeight = -info.bmHeight, .biPlanes = 1, .biBitCount = 32}};
    if (GetDIBits(screen, bitmap, 0, info.bmHeight, out, &rows, DIB_RGB_COLORS) != info.bmHeight) goto done;
    for (uint8_t *p = out, *end = out + 4 * (size_t)info.bmWidth * info.bmHeight; p < end; p += 4) {
        uint8_t blue = p[0];
        p[0] = p[2];
        p[2] = blue;
        p[3] = 255;
    }
    *w = info.bmWidth;
    *h = info.bmHeight;
    ok = 1;
done:
    if (screen) ReleaseDC(NULL, screen);
    if (bitmap) DeleteObject(bitmap);
    if (item) IShellItemImageFactory_Release(item);
    if (SUCCEEDED(init)) CoUninitialize();
    return ok;
}
