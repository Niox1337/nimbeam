// Makes the lines a mouse wheel counts as tall as three lines of text. A trackpad counts points and keeps them.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>

static const double NOTCH = 6, FAST = 5;
static double (*plain_x)(id, SEL), (*plain_y)(id, SEL);

static double further(NSEvent *event, double delta) {
    NSEventModifierFlags held = event.modifierFlags;
    // With Command the wheel zooms.
    if (event.hasPreciseScrollingDeltas || held & NSEventModifierFlagCommand) return delta;
    return delta * NOTCH * (held & NSEventModifierFlagOption ? FAST : 1);
}
static double further_x(NSEvent *event, SEL name) { return further(event, plain_x(event, name)); }
static double further_y(NSEvent *event, SEL name) { return further(event, plain_y(event, name)); }

void nimbeam_wheel(void) {
    if (plain_x) return;
    Method x = class_getInstanceMethod(NSEvent.class, @selector(scrollingDeltaX));
    Method y = class_getInstanceMethod(NSEvent.class, @selector(scrollingDeltaY));
    plain_x = (double (*)(id, SEL))method_getImplementation(x);
    plain_y = (double (*)(id, SEL))method_getImplementation(y);
    method_setImplementation(x, (IMP)further_x);
    method_setImplementation(y, (IMP)further_y);
}
