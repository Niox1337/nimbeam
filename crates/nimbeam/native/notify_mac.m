#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <stdint.h>

@interface NimbeamNotices : NSObject <UNUserNotificationCenterDelegate>
@property void (*clicked)(uint64_t);
@end

@implementation NimbeamNotices
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
    didReceiveNotificationResponse:(UNNotificationResponse *)response
             withCompletionHandler:(void (^)(void))done {
    if ([response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier])
        self.clicked(strtoull(response.notification.request.identifier.UTF8String, NULL, 10));
    done();
}
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))done {
    done(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionSound);
}
@end

// A program outside an application bundle has no notification centre.
static UNUserNotificationCenter *center(void) {
    return NSBundle.mainBundle.bundleIdentifier ? UNUserNotificationCenter.currentNotificationCenter : nil;
}

void nimbeam_watch_notices(void (*clicked)(uint64_t)) {
    static NimbeamNotices *notices;
    notices = [NimbeamNotices new];
    notices.clicked = clicked;
    center().delegate = notices;
}

// Asks for the permission and tells whether the user has refused it.
void nimbeam_allow_notices(void (*refused)(uint64_t)) {
    [center() requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge
                            completionHandler:^(BOOL granted, __unused NSError *error) {
        if (!granted) refused(UINT64_MAX);
    }];
}

void nimbeam_notify(uint64_t thread, const char *title, const char *body) {
    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
    content.title = @(title) ?: @"";
    content.body = @(body) ?: @"";
    content.sound = UNNotificationSound.defaultSound;
    NSString *name = [NSString stringWithFormat:@"%llu", thread];
    UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:name content:content trigger:nil];
    UNUserNotificationCenter *notices = center();
    [notices requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge
                           completionHandler:^(BOOL granted, __unused NSError *error) {
        if (granted) [notices addNotificationRequest:request withCompletionHandler:nil];
    }];
}

void nimbeam_forget_notice(uint64_t thread) {
    [center() removeDeliveredNotificationsWithIdentifiers:@[[NSString stringWithFormat:@"%llu", thread]]];
}
