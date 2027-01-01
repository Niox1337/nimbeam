// Makes the notches of a mouse wheel scroll further while Alt is held. Parts of a notch come from a touchpad and stay as they are.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

#define FAST 5

static LRESULT CALLBACK further(int code, WPARAM removed, LPARAM data) {
    MSG *message = (MSG *)data;
    if (code == HC_ACTION && removed == PM_REMOVE &&
        (message->message == WM_MOUSEWHEEL || message->message == WM_MOUSEHWHEEL)) {
        int delta = GET_WHEEL_DELTA_WPARAM(message->wParam) * FAST;
        if (delta % (WHEEL_DELTA * FAST) == 0 && delta == (SHORT)delta && GetKeyState(VK_MENU) < 0)
            message->wParam = MAKEWPARAM(LOWORD(message->wParam), (WORD)delta);
    }
    return CallNextHookEx(NULL, code, removed, data);
}

void nimbeam_wheel(void) {
    SetWindowsHookExW(WH_GETMESSAGE, further, NULL, GetCurrentThreadId());
}
