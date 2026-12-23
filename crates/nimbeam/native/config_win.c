#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct { HANDLE stop, changes; } Watch;
void nimbeam_free(Watch *w) {
    FindCloseChangeNotification(w->changes);
    CloseHandle(w->stop);
    free(w);
}
Watch *nimbeam_watch(const uint8_t *bytes, size_t len) {
    WCHAR path[32768];
    if (len > INT_MAX) return NULL;
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)bytes, (int)len, path, 32767);
    if (!n) return NULL;
    path[n] = 0;
    Watch *w = calloc(1, sizeof(Watch));
    if (!w) return NULL;
    w->stop = CreateEventW(NULL, TRUE, FALSE, NULL);
    w->changes = FindFirstChangeNotificationW(path, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE);
    if (!w->stop || w->changes == INVALID_HANDLE_VALUE) {
        if (w->stop) CloseHandle(w->stop);
        if (w->changes != INVALID_HANDLE_VALUE) FindCloseChangeNotification(w->changes);
        free(w);
        return NULL;
    }
    return w;
}
int nimbeam_wait(Watch *w) {
    HANDLE events[] = {w->stop, w->changes};
    if (WaitForMultipleObjects(2, events, FALSE, INFINITE) != WAIT_OBJECT_0 + 1) return 0;
    return FindNextChangeNotification(w->changes);
}
void nimbeam_stop(Watch *w) { SetEvent(w->stop); }
