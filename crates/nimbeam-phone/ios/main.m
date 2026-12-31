#import <UIKit/UIKit.h>
#import <PhotosUI/PhotosUI.h>
#import <ImageIO/ImageIO.h>
#include <stdbool.h>
#include <string.h>

void nimbeam_main(const char *directory);
void nimbeam_wake(void);

// UIKit and the Rust interface run on the same thread.
static NSString *taken_link;
static bool activated;
static bool back;
static __weak UIWindow *phone;
static __weak UIWindowScene *scene;
static __weak UIScreenEdgePanGestureRecognizer *edge;

void nimbeam_photo(const void *jpeg, size_t n, const void *png, size_t m);

@interface NimbeamPicker : NSObject <PHPickerViewControllerDelegate>
@end

static NimbeamPicker *pickerDelegate;

@implementation NimbeamPicker
- (void)picker:(PHPickerViewController *)picker didFinishPicking:(NSArray<PHPickerResult *> *)results {
    [picker dismissViewControllerAnimated:!UIAccessibilityIsReduceMotionEnabled() completion:nil];
    [self read:results at:0];
}

- (void)read:(NSArray<PHPickerResult *> *)results at:(NSUInteger)i {
    if (i == results.count) {
        nimbeam_photo(NULL, 0, NULL, 0);
        return;
    }
    [results[i].itemProvider loadFileRepresentationForTypeIdentifier:@"public.image"
        completionHandler:^(NSURL *url, NSError *error) {
        @autoreleasepool {
            CGImageSourceRef source = url ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL) : NULL;
            NSDictionary *options = @{
                (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
                (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @2048
            };
            CGImageRef scaled = source ? CGImageSourceCreateThumbnailAtIndex(source, 0,
                (__bridge CFDictionaryRef)options) : NULL;
            if (source) CFRelease(source);
            UIImage *image = scaled ? [UIImage imageWithCGImage:scaled] : nil;
            if (scaled) CGImageRelease(scaled);
            NSData *jpg = image ? UIImageJPEGRepresentation(image, 0.88) : nil;
            if (jpg) {
                CGSize size = image.size;
                CGFloat scale = 144 / MIN(size.width, size.height);
                CGFloat w = size.width * scale, h = size.height * scale;
                UIGraphicsImageRendererFormat *format = [UIGraphicsImageRendererFormat defaultFormat];
                format.scale = 1;
                UIGraphicsImageRenderer *renderer = [[UIGraphicsImageRenderer alloc]
                    initWithSize:CGSizeMake(144, 144) format:format];
                NSData *png = [renderer PNGDataWithActions:^(UIGraphicsImageRendererContext *context) {
                    [image drawInRect:CGRectMake((144 - w) / 2, (144 - h) / 2, w, h)];
                }];
                if (png) nimbeam_photo(jpg.bytes, jpg.length, png.bytes, png.length);
                else nimbeam_photo("", 0, "", 0);
            } else nimbeam_photo("", 0, "", 0);
        }
        [self read:results at:i + 1];
    }];
}
@end

void nimbeam_pick(size_t count) {
    pickerDelegate = [NimbeamPicker new];
    PHPickerConfiguration *configuration = [PHPickerConfiguration new];
    configuration.filter = [PHPickerFilter imagesFilter];
    configuration.selectionLimit = count;
    PHPickerViewController *picker = [[PHPickerViewController alloc] initWithConfiguration:configuration];
    picker.delegate = pickerDelegate;
    picker.modalInPresentation = YES;
    [phone.rootViewController presentViewController:picker animated:!UIAccessibilityIsReduceMotionEnabled() completion:nil];
}

static void keep_link(NSSet<UIOpenURLContext *> *contexts) {
    for (UIOpenURLContext *context in contexts) {
        NSURL *url = context.URL;
        if ([url.scheme.lowercaseString isEqualToString:@"nimbeam"]) {
            taken_link = url.absoluteString;
            nimbeam_wake();
            return;
        }
    }
}

// Tracks the part of the window covered by the docked keyboard.
@interface NimbeamKeyboard : UIView
@end

@implementation NimbeamKeyboard
- (void)layoutSubviews {
    [super layoutSubviews];
    nimbeam_wake();
}

- (void)traitCollectionDidChange:(UITraitCollection *)previous {
    [super traitCollectionDidChange:previous];
    nimbeam_wake();
}

- (void)swipe:(UIScreenEdgePanGestureRecognizer *)pan {
    if (pan.state != UIGestureRecognizerStateEnded) return;
    CGPoint delta = [pan translationInView:pan.view];
    if (delta.x >= 44 && delta.x > fabs(delta.y)) {
        back = true;
        nimbeam_wake();
    }
}
@end

static void fit_window(UIWindowScene *target) {
    if (@available(iOS 26.0, *)) {
        phone.frame = target.effectiveGeometry.coordinateSpace.bounds;
    } else {
        phone.frame = target.coordinateSpace.bounds;
    }
}

// The scene and the window are created independently. Keep the window across reconnections.
static void attach(void) {
    UIWindow *window = phone;
    UIWindowScene *target = scene;
    if (!window || !target) return;
    if (window.windowScene != target) {
        window.windowScene = target;
    }
    fit_window(target);
    if (!window.isKeyWindow) [window makeKeyAndVisible];
}

static void window_visible(UIWindow *window) {
    if (phone || ![window isKindOfClass:NSClassFromString(@"WinitUIWindow")]) return;
    phone = window;
    attach();

    UIView *view = window.rootViewController.view;
    NimbeamKeyboard *keyboard = [NimbeamKeyboard new];
    keyboard.userInteractionEnabled = NO;
    keyboard.translatesAutoresizingMaskIntoConstraints = NO;
    [view addSubview:keyboard];
    [NSLayoutConstraint activateConstraints:@[
        [keyboard.leadingAnchor constraintEqualToAnchor:view.leadingAnchor],
        [keyboard.trailingAnchor constraintEqualToAnchor:view.trailingAnchor],
        [keyboard.bottomAnchor constraintEqualToAnchor:view.bottomAnchor],
        [keyboard.topAnchor constraintEqualToAnchor:view.keyboardLayoutGuide.topAnchor]
    ]];

    UIScreenEdgePanGestureRecognizer *pan = [[UIScreenEdgePanGestureRecognizer alloc]
        initWithTarget:keyboard action:@selector(swipe:)];
    pan.edges = UIRectEdgeLeft;
    pan.enabled = NO;
    [view addGestureRecognizer:pan];
    edge = pan;
}

@interface NimbeamScene : UIResponder <UIWindowSceneDelegate>
@end

@implementation NimbeamScene
- (void)scene:(UIScene *)connected willConnectToSession:(UISceneSession *)session
      options:(UISceneConnectionOptions *)options {
    scene = (UIWindowScene *)connected;
    attach();
    keep_link(options.URLContexts);
}

- (void)scene:(UIScene *)sender openURLContexts:(NSSet<UIOpenURLContext *> *)contexts {
    keep_link(contexts);
}

- (void)sceneDidBecomeActive:(UIScene *)sender {
    activated = true;
    nimbeam_wake();
}

- (void)sceneDidDisconnect:(UIScene *)sender {
    if (sender == scene) {
        scene = nil;
        phone.windowScene = nil;
    }
}

- (void)windowScene:(UIWindowScene *)sender didUpdateCoordinateSpace:(id<UICoordinateSpace>)previous
 interfaceOrientation:(UIInterfaceOrientation)orientation traitCollection:(UITraitCollection *)traits {
    fit_window(sender);
    nimbeam_wake();
}

- (void)windowScene:(UIWindowScene *)sender didUpdateEffectiveGeometry:(UIWindowSceneGeometry *)previous {
    fit_window(sender);
    nimbeam_wake();
}
@end

typedef struct {
    float keyboard;
    float height;
    float scale;
    bool dark;
    bool reduce_motion;
    bool resumed;
    bool swipe;
} Display;

void nimbeam_dress(NSInteger style) {
    if (phone.overrideUserInterfaceStyle != style) {
        phone.overrideUserInterfaceStyle = (UIUserInterfaceStyle)style;
    }
}

Display nimbeam_display(void) {
    UIWindow *window = phone;
    UIView *view = window.rootViewController.view;
    UIEdgeInsets safe = window.safeAreaInsets;
    CGFloat keyboard = MAX(0, view.keyboardLayoutGuide.layoutFrame.size.height - safe.bottom);
    UIFont *body = [UIFont preferredFontForTextStyle:UIFontTextStyleBody
                     compatibleWithTraitCollection:view.traitCollection];
    Display display = {
        keyboard, window.bounds.size.height - safe.top - safe.bottom - keyboard,
        body.pointSize / 17, view.traitCollection.userInterfaceStyle == UIUserInterfaceStyleDark,
        UIAccessibilityIsReduceMotionEnabled(), activated, back
    };
    activated = back = false;
    return display;
}

void nimbeam_deep(bool on) {
    edge.enabled = on;
}

bool nimbeam_pad(void) {
    return UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPad;
}

// Returns the link once. The caller frees the copy.
char *nimbeam_link(void) {
    char *link = taken_link ? strdup(taken_link.UTF8String) : NULL;
    taken_link = nil;
    return link;
}

void nimbeam_open(const char *address) {
    NSString *text = [NSString stringWithUTF8String:address];
    NSURL *url = text ? [NSURL URLWithString:text] : nil;
    if (url) {
        dispatch_async(dispatch_get_main_queue(), ^{
            [UIApplication.sharedApplication openURL:url options:@{} completionHandler:nil];
        });
    }
}

bool nimbeam_save(const char *path, const void *bytes, size_t length) {
    NSURL *file = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
    NSData *data = [NSData dataWithBytes:bytes length:length];
    NSDataWritingOptions options = NSDataWritingAtomic | NSDataWritingFileProtectionComplete;
    return [file.URLByDeletingLastPathComponent setResourceValue:@YES
        forKey:NSURLIsExcludedFromBackupKey error:nil]
        && [data writeToURL:file options:options error:nil]
        && [file setResourceValue:@YES forKey:NSURLIsExcludedFromBackupKey error:nil];
}

int main(void) {
    @autoreleasepool {
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        [center addObserverForName:UIWindowDidBecomeVisibleNotification object:nil queue:nil
                        usingBlock:^(NSNotification *note) { window_visible(note.object); }];
        [center addObserverForName:UIAccessibilityReduceMotionStatusDidChangeNotification
                           object:nil queue:nil
                       usingBlock:^(NSNotification *note) { nimbeam_wake(); }];

        NSURL *folder = [NSFileManager.defaultManager URLForDirectory:NSApplicationSupportDirectory
            inDomain:NSUserDomainMask appropriateForURL:nil create:YES error:nil];
        if (!folder) return 1;
        nimbeam_main(folder.fileSystemRepresentation);
    }
    return 0;
}
