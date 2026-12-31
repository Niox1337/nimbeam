#import <Foundation/Foundation.h>
#import <IOKit/ps/IOPowerSources.h>
#import <IOKit/ps/IOPSKeys.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#include <stdint.h>

uint32_t nimbeam_plugged_in(void) {
    CFTypeRef info = IOPSCopyPowerSourcesInfo();
    if (!info) return 0;
    CFStringRef source = IOPSGetProvidingPowerSourceType(info);
    BOOL mains = source && CFEqual(source, CFSTR(kIOPMACPowerKey));
    CFRelease(info);
    return mains;
}

// The display may still turn off and lock.
uint32_t nimbeam_awake(uint32_t on) {
    static IOPMAssertionID held = kIOPMNullAssertionID;
    if (held != kIOPMNullAssertionID) {
        IOPMAssertionRelease(held);
        held = kIOPMNullAssertionID;
    }
    if (!on) return 1;
    CFStringRef kind = kIOPMAssertPreventUserIdleSystemSleep;
    if (IOPMAssertionCreateWithName(kind, kIOPMAssertionLevelOn, CFSTR("Agents are working"), &held) != kIOReturnSuccess) held = kIOPMNullAssertionID;
    return held != kIOPMNullAssertionID;
}
