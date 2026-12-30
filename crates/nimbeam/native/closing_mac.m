#import <AppKit/AppKit.h>
#include <stdint.h>

// Only the red button changes action. AppKit restores a hidden app on a Dock click.
void nimbeam_background(uint32_t working) {
    static __weak NSButton *button;
    static __weak id target;
    static SEL action;
    if (!working) {
        button.target = target;
        button.action = action;
        button = nil;
        return;
    }
    for (NSWindow *window in NSApp.windows) {
        if ([window isKindOfClass:NSPanel.class] || !(window.styleMask & NSWindowStyleMaskClosable)) continue;
        button = [window standardWindowButton:NSWindowCloseButton];
        if (!button) continue;
        target = button.target;
        action = button.action;
        button.target = NSApp;
        button.action = @selector(hide:);
        break;
    }
}

uint32_t nimbeam_visible(void) {
    return (NSApp.occlusionState & NSApplicationOcclusionStateVisible) != 0;
}

void nimbeam_reveal(void) {
    if (NSApp.hidden) [NSApp unhide:nil];
    [NSApp activate];
}

// An empty unified toolbar centers the window buttons in the header row. Full screen has no buttons.
void nimbeam_title_bar(void) {
    for (NSWindow *window in NSApp.windows) {
        if (!(window.styleMask & NSWindowStyleMaskTitled)) continue;
        if ([window isKindOfClass:NSPanel.class] || !(window.styleMask & NSWindowStyleMaskFullSizeContentView)) continue;
        BOOL full = (window.styleMask & NSWindowStyleMaskFullScreen) != 0;
        if (full == !window.toolbar) continue;
        window.toolbarStyle = NSWindowToolbarStyleUnified;
        window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
        window.toolbar = full ? nil : [NSToolbar new];
    }
}
