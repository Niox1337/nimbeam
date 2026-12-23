#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#include "pictures.h"

static int draw(Canvas c, CGImageSourceRef source, Placement *p) {
    NSString *type = (__bridge NSString *)CGImageSourceGetType(source);
    if (![@[@"public.png", @"public.jpeg", @"org.webmproject.webp", @"public.heic", @"public.heif", @"com.compuserve.gif", @"public.avif"] containsObject:type]) return 0;
    NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
    NSUInteger w = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
    NSUInteger h = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
    if (!valid_size(w, h)) return 0;
    int orientation = [info[(__bridge NSString *)kCGImagePropertyOrientation] intValue];
    *p = orientation >= 5 && orientation <= 8 ? placement(c, h, w) : placement(c, w, h);
    NSDictionary *options = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(MIN(MAX(w, h), (NSUInteger)MAX(p->w, p->h))),
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES
    };
    CGImageRef image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
    if (!image) return 0;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef context = CGBitmapContextCreate(c.pixels, c.width, c.height, 8, 4 * c.width, space,
                                                 kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(space);
    if (context) {
        CGContextSetInterpolationQuality(context, kCGInterpolationHigh);
        CGContextDrawImage(context, CGRectMake(p->x, c.height - p->y - p->h, p->w, p->h), image);
        CGContextRelease(context);
    }
    CGImageRelease(image);
    return context && CGImageSourceGetStatusAtIndex(source, 0) == kCGImageStatusComplete;
}

static int decode(Canvas c, const uint8_t *bytes, size_t len, Placement *p) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO];
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
        if (!source) return 0;
        int ok = CGImageSourceGetCount(source) > 0 && draw(c, source, p);
        CFRelease(source);
        return ok;
    }
}
