#import <AVFoundation/AVFoundation.h>

// Draws a frame from the start of a video as opaque RGBA, at most w by h pixels.
int32_t nimbeam_frame(const char *path, int32_t *w, int32_t *h, uint8_t *out) {
    @autoreleasepool {
        AVURLAsset *asset = [AVURLAsset assetWithURL:[NSURL fileURLWithPath:@(path)]];
        AVAssetImageGenerator *frames = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        frames.appliesPreferredTrackTransform = YES;
        frames.maximumSize = CGSizeMake(*w, *h);
        CMTime half = CMTimeMultiplyByRatio(asset.duration, 1, 2);
        NSValue *time = [NSValue valueWithCMTime:CMTimeMinimum(CMTimeMake(1, 1), half)];
        __block CGImageRef image = NULL;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [frames generateCGImagesAsynchronouslyForTimes:@[time]
                                     completionHandler:^(CMTime asked, CGImageRef frame, CMTime actual,
                                                         AVAssetImageGeneratorResult result, NSError *error) {
            (void)asked, (void)actual, (void)result, (void)error;
            image = CGImageRetain(frame);
            dispatch_semaphore_signal(done);
        }];
        dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
        if (!image) return 0;
        size_t width = CGImageGetWidth(image), height = CGImageGetHeight(image);
        CGContextRef context = NULL;
        if (width && height && width <= (size_t)*w && height <= (size_t)*h) {
            CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            context = CGBitmapContextCreate(out, width, height, 8, 4 * width, space,
                                            kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big);
            CGColorSpaceRelease(space);
        }
        if (context) {
            CGContextDrawImage(context, CGRectMake(0, 0, width, height), image);
            CGContextRelease(context);
            *w = (int32_t)width;
            *h = (int32_t)height;
        }
        CGImageRelease(image);
        return context != NULL;
    }
}
