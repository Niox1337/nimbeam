// Reads whether macOS shows dark windows and asks for less motion, and signals when that changes.
#import <AppKit/AppKit.h>
#include <fcntl.h>
#include <stdint.h>
#include <unistd.h>

static int ends[2] = { -1, -1 };

// A descriptor that becomes readable after each change, or -1.
int32_t nimbeam_appearance_fd(void) {
    if (ends[0] >= 0) return ends[0];
    if (pipe(ends) != 0) return -1;
    for (int i = 0; i < 2; i++) {
        fcntl(ends[i], F_SETFL, O_NONBLOCK);
        fcntl(ends[i], F_SETFD, FD_CLOEXEC);
    }
    [[NSDistributedNotificationCenter defaultCenter] addObserverForName:@"AppleInterfaceThemeChangedNotification" object:nil queue:nil
        usingBlock:^(NSNotification *note) {
            (void)note;
            (void)!write(ends[1], "x", 1);
        }];
    [[[NSWorkspace sharedWorkspace] notificationCenter] addObserverForName:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification object:nil queue:nil
        usingBlock:^(NSNotification *note) {
            (void)note;
            (void)!write(ends[1], "x", 1);
        }];
    NSNotificationCenter *system = [NSNotificationCenter defaultCenter];
    void (^wake)(NSNotification *) = ^(NSNotification *note) {
        (void)note;
        (void)!write(ends[1], "x", 1);
    };
    [system addObserverForName:NSSystemClockDidChangeNotification object:nil queue:nil usingBlock:wake];
    [system addObserverForName:NSSystemTimeZoneDidChangeNotification object:nil queue:nil usingBlock:wake];
    [[[NSWorkspace sharedWorkspace] notificationCenter] addObserverForName:NSWorkspaceDidWakeNotification object:nil queue:nil usingBlock:wake];
    return ends[0];
}

// 1 when windows are dark. Takes back the signal of the last change.
uint32_t nimbeam_dark(void) {
    char drop[16];
    while (ends[0] >= 0 && read(ends[0], drop, sizeof drop) > 0) {}
    @autoreleasepool {
        return [[[NSUserDefaults standardUserDefaults] stringForKey:@"AppleInterfaceStyle"] isEqualToString:@"Dark"];
    }
}

// 1 when the user asks for less motion.
uint32_t nimbeam_still(void) {
    @autoreleasepool {
        return [[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion];
    }
}
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>
#include <stdint.h>
uint64_t nimbeam_font_families(uint8_t *out, size_t cap) {
    @autoreleasepool {
        NSArray *families = CFBridgingRelease(CTFontManagerCopyAvailableFontFamilyNames());
        size_t n = 0;
        for (NSString *family in families) {
            NSData *bytes = [family dataUsingEncoding:NSUTF8StringEncoding];
            if (bytes.length == 0 || bytes.length >= cap - n) continue;
            memcpy(out + n, bytes.bytes, bytes.length);
            n += bytes.length;
            out[n++] = '\n';
        }
        return n;
    }
}
