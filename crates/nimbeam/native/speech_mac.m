#import <AVFoundation/AVFoundation.h>
#import <Carbon/Carbon.h>
#import <Speech/Speech.h>
#include <stdint.h>

// What a report says: words, words that end a sentence, no permission, no recognizer.
enum { WORDS, SENTENCE, DENIED, UNAVAILABLE };
typedef void (*Heard)(uint32_t kind, const char *text);

static AVAudioEngine *engine;
static SFSpeechAudioBufferRecognitionRequest *request;
static SFSpeechRecognitionTask *task;
static uint64_t turn;

// The language of the keyboard, else the one of the system.
static SFSpeechRecognizer *recognizer(void) {
    TISInputSourceRef source = TISCopyCurrentKeyboardInputSource();
    NSArray *languages = source ? (__bridge NSArray *)TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages) : nil;
    NSString *language = languages.firstObject;
    if (source) CFRelease(source);
    NSString *system = NSLocale.preferredLanguages.firstObject ?: @"en-US";
    if (!language || [system hasPrefix:[language componentsSeparatedByString:@"-"][0]]) language = system;
    SFSpeechRecognizer *found = [[SFSpeechRecognizer alloc] initWithLocale:[NSLocale localeWithLocaleIdentifier:language]];
    return found ?: [SFSpeechRecognizer new];
}

void nimbeam_hush(void) {
    turn++;
    if (!engine) return;
    [engine.inputNode removeTapOnBus:0];
    [engine stop];
    [request endAudio];
    [task cancel];
    engine = nil;
    request = nil;
    task = nil;
}

static void start(Heard heard) {
    SFSpeechRecognizer *speech = recognizer();
    engine = [AVAudioEngine new];
    AVAudioFormat *format = [engine.inputNode outputFormatForBus:0];
    if (!speech.available || !format.channelCount || !format.sampleRate) {
        engine = nil;
        heard(UNAVAILABLE, "");
        return;
    }
    request = [SFSpeechAudioBufferRecognitionRequest new];
    request.shouldReportPartialResults = YES;
    request.addsPunctuation = YES;
    request.requiresOnDeviceRecognition = speech.supportsOnDeviceRecognition;
    SFSpeechAudioBufferRecognitionRequest *into = request;
    // A device that changes at this moment raises an exception.
    @try {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        [engine.inputNode installTapOnBus:0 bufferSize:1024 format:format block:^(AVAudioPCMBuffer *buffer, __unused AVAudioTime *when) {
            [into appendAudioPCMBuffer:buffer];
        }];
#pragma clang diagnostic pop
    } @catch (NSException *) {
        engine = nil;
        request = nil;
        heard(UNAVAILABLE, "");
        return;
    }
    uint64_t mine = turn;
    task = [speech recognitionTaskWithRequest:request resultHandler:^(SFSpeechRecognitionResult *result, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (mine != turn) return;
            if (result) heard(result.speechRecognitionMetadata ? SENTENCE : WORDS, result.bestTranscription.formattedString.UTF8String);
            if (error || result.isFinal) heard(UNAVAILABLE, "");
        });
    }];
    [engine prepare];
    if (![engine startAndReturnError:nil]) {
        nimbeam_hush();
        heard(UNAVAILABLE, "");
    }
}

void nimbeam_listen(Heard heard) {
    nimbeam_hush();
    // macOS ends a program that asks without a description in its bundle.
    if (![NSBundle.mainBundle objectForInfoDictionaryKey:@"NSSpeechRecognitionUsageDescription"]) {
        heard(UNAVAILABLE, "");
        return;
    }
    uint64_t mine = turn;
    [SFSpeechRecognizer requestAuthorization:^(SFSpeechRecognizerAuthorizationStatus status) {
        void (^answer)(BOOL) = ^(BOOL allowed) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (mine != turn) return;
                if (allowed) start(heard);
                else heard(DENIED, "");
            });
        };
        if (status != SFSpeechRecognizerAuthorizationStatusAuthorized) answer(NO);
        else [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:answer];
    }];
}
