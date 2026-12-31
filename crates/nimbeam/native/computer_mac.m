#import <AppKit/AppKit.h>
#include <stdint.h>

static void copy(NSString *text, char *into, size_t size) {
    strlcpy(into, text.UTF8String ?: "", size);
}

// Finds an application by name or bundle identifier. Answers 0 for none and 2 for a browser.
uint32_t nimbeam_find_app(const char *name, char *identifier, char *label, size_t size) {
    @autoreleasepool {
        NSString *wanted = [NSString stringWithUTF8String:name];
        if (!wanted.length) return 0;
        NSWorkspace *space = NSWorkspace.sharedWorkspace;
        NSURL *url = nil;
        for (NSRunningApplication *app in space.runningApplications) {
            if (app.activationPolicy != NSApplicationActivationPolicyRegular || !app.localizedName || !app.bundleIdentifier) continue;
            if ([app.localizedName caseInsensitiveCompare:wanted] && [app.bundleIdentifier caseInsensitiveCompare:wanted]) continue;
            url = app.bundleURL;
            break;
        }
        if (!url) url = [space URLForApplicationWithBundleIdentifier:wanted];
        if (!url) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
            NSString *path = [space fullPathForApplication:wanted];
#pragma clang diagnostic pop
            url = path ? [NSURL fileURLWithPath:path] : nil;
        }
        NSString *found = url ? [NSBundle bundleWithURL:url].bundleIdentifier : nil;
        if (!found) return 0;
        copy(found, identifier, size);
        copy([NSFileManager.defaultManager displayNameAtPath:url.path], label, size);
        NSURL *page = [NSURL URLWithString:@"https://example.com"];
        for (NSURL *browser in [space URLsForApplicationsToOpenURL:page]) {
            if ([[NSBundle bundleWithURL:browser].bundleIdentifier isEqualToString:found]) return 2;
        }
        return 1;
    }
}

void nimbeam_open_apps(void (*add)(const char *name, const char *identifier)) {
    @autoreleasepool {
        for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
            if (app.activationPolicy != NSApplicationActivationPolicyRegular || !app.localizedName || !app.bundleIdentifier) continue;
            add(app.localizedName.UTF8String, app.bundleIdentifier.UTF8String);
        }
    }
}

int32_t nimbeam_app_pid(const char *identifier) {
    @autoreleasepool {
        NSString *wanted = [NSString stringWithUTF8String:identifier];
        return [NSRunningApplication runningApplicationsWithBundleIdentifier:wanted].firstObject.processIdentifier;
    }
}
