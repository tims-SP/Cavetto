// Spec: docs/specs/capability-and-platform.md. Compile with ARC, C++17, iOS 16+.
#import <UIKit/UIKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include "picker_state.hpp"

@interface CVDocumentSession : NSObject <UIDocumentPickerDelegate, UIAdaptivePresentationControllerDelegate>
@property(nonatomic) uint64_t token;
@property(nonatomic) CVPickerRead reader;
@property(nonatomic) CVPickerLive live;
@property(atomic) BOOL cancelled;
@property(nonatomic) BOOL finishing;
@property(nonatomic, strong) UIDocumentPickerViewController *picker;
@property(nonatomic, strong) NSFileCoordinator *coordinator;
@property(nonatomic, weak) UIViewController *host;
@property(nonatomic, weak) UIWindow *boundWindow;
@property(nonatomic, strong) UIScene *boundScene;
- (BOOL)hasCurrentWindow;
- (void)sceneRetired:(NSNotification *)notification;
- (void)finish:(CVPickerResult)result;
@end

// Both UIKit delegates are weak. Hold the current session through the worker turn.
static CVDocumentSession *current;
static cavetto_ios::PickerState state;

static CVPickerResult readDocument(NSURL *url, NSFileCoordinator *coordinator,
                                   CVDocumentSession *session) {
    if (session.cancelled) return CVPickerCancelled;
    if (!url.isFileURL) return CVPickerInvalidFile;
    return cavetto_ios::scoped_read(
        [&] { return [url startAccessingSecurityScopedResource]; },
        [&] { [url stopAccessingSecurityScopedResource]; },
        [&] {
            __block CVPickerResult result = CVPickerIOError;
            NSError *error = nil;
            [coordinator coordinateReadingItemAtURL:url options:0 error:&error
                byAccessor:^(NSURL *item) {
                    const char *path = item.isFileURL ? item.fileSystemRepresentation : nullptr;
                    if (session.cancelled) result = CVPickerCancelled;
                    else result = path ? session.reader(session.token, path) : CVPickerInvalidFile;
                }];
            return error ? CVPickerIOError : result;
        });
}

@implementation CVDocumentSession
- (BOOL)hasCurrentWindow {
    UIWindow *window = self.host.viewIfLoaded.window;
    UIScene *scene = window.windowScene;
    return cavetto_ios::current_window(
        window && window == self.boundWindow, scene && scene == self.boundScene,
        !window.hidden && window.alpha > 0,
        scene.activationState == UISceneActivationStateForegroundActive);
}
- (void)sceneRetired:(NSNotification *)notification {
    if (notification.object == self.boundScene) CVPickerCancelFromAnyThread(self.token);
}
- (void)finish:(CVPickerResult)result {
    uint64_t token = self.token;
    if (current != self || self.finishing) return;
    self.finishing = YES;

    UIDocumentPickerViewController *picker = self.picker;
    picker.delegate = nil;
    picker.presentationController.delegate = nil;
    self.picker = nil;
    self.coordinator = nil;

    // Wait for UIKit to release the presenter before a callback can retry.
    void (^deliver)(void) = ^{
        if (current != self) return;
        // Keep lifecycle cancellation armed through UIKit dismissal completion.
        [[NSNotificationCenter defaultCenter] removeObserver:self];
        if (result == CVPickerSelected && ![self hasCurrentWindow]) self.cancelled = YES;
        self.boundScene = nil;
        current = nil;
        state.finish(token, self.cancelled ? CVPickerCancelled : result);
    };
    if (picker.isBeingDismissed &&
        [picker.transitionCoordinator animateAlongsideTransition:nil
            completion:^(id<UIViewControllerTransitionCoordinatorContext>) {
                deliver();
            }]) return;
    if (picker.presentingViewController && !picker.isBeingDismissed) {
        [picker dismissViewControllerAnimated:NO completion:deliver];
    } else {
        deliver();
    }
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)controller {
    if (controller == self.picker && state.waiting(self.token)) [self finish:CVPickerCancelled];
}

- (void)presentationControllerDidDismiss:(UIPresentationController *)controller {
    if (controller.presentedViewController == self.picker && state.waiting(self.token))
        [self finish:CVPickerCancelled];
}

- (void)documentPicker:(UIDocumentPickerViewController *)controller
    didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    uint64_t token = self.token;
    if (controller != self.picker || !state.select(token)) return;
    if (urls.count != 1) {
        [self finish:CVPickerInvalidFile];
        return;
    }
    NSURL *url = urls.firstObject;
    NSFileCoordinator *coordinator = [[NSFileCoordinator alloc] initWithFilePresenter:nil];
    self.coordinator = coordinator;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            CVPickerResult result = readDocument(url, coordinator, self);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self finish:result];
            });
        }
    });
}
@end

uint64_t CVPickerStart(void *presenter, const char *app, CVPickerRead read, CVPickerDone done) {
    return CVPickerStartChecked(presenter, app, read, done, nullptr);
}

uint64_t CVPickerStartChecked(void *presenter, const char *app, CVPickerRead read, CVPickerDone done, CVPickerLive live) {
    NSCParameterAssert([NSThread isMainThread] && app && read && done);
    uint64_t token = state.begin(done);
    if (!token) return 0;
    CVDocumentSession *session = [CVDocumentSession new];
    current = session;
    session.token = token;
    session.reader = read;
    session.live = live;
    UIViewController *host = (__bridge UIViewController *)presenter;
    session.host = host;
    session.boundWindow = host.viewIfLoaded.window;
    session.boundScene = session.boundWindow.windowScene;
    NSString *name = [NSString stringWithUTF8String:app];
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!state.waiting(token)) return;
        if (session.live && !session.live(token)) { [session finish:CVPickerCancelled]; return; }
        if (![session hasCurrentWindow]) { [session finish:CVPickerCancelled]; return; }
        if (!name.length || host.presentedViewController ||
            host.isBeingDismissed || host.isBeingPresented) {
            [session finish:CVPickerIOError];
            return;
        }
        [[NSNotificationCenter defaultCenter] addObserver:session selector:@selector(sceneRetired:) name:UISceneWillDeactivateNotification object:session.boundScene];
        [[NSNotificationCenter defaultCenter] addObserver:session selector:@selector(sceneRetired:) name:UISceneDidDisconnectNotification object:session.boundScene];
        NSMutableArray<UTType *> *types = [NSMutableArray arrayWithObject:UTTypeXML];
        for (NSString *suffix in @[@"rss", @"atom"]) {
            UTType *type = [UTType typeWithFilenameExtension:suffix conformingToType:UTTypeData];
            if (type) [types addObject:type];
        }
        UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
            initForOpeningContentTypes:types asCopy:NO];
        session.picker = picker;
        picker.title = name;
        picker.allowsMultipleSelection = NO;
        picker.delegate = session;
        [host presentViewController:picker animated:NO completion:nil];
        picker.presentationController.delegate = session;
        if (!picker.presentingViewController) [session finish:CVPickerIOError];
    });
    return token;
}

void CVPickerCancel(uint64_t token) {
    NSCParameterAssert([NSThread isMainThread]);
    CVDocumentSession *session = current;
    if (!token || session.token != token) return;
    session.cancelled = YES;
    [session.coordinator cancel];
    [session finish:CVPickerCancelled];
}

void CVPickerCancelFromAnyThread(uint64_t token) {
    if ([NSThread isMainThread]) CVPickerCancel(token);
    else dispatch_async(dispatch_get_main_queue(), ^{ CVPickerCancel(token); });
}

void *CVPickerPresenterForView(void *raw) {
    if (![NSThread isMainThread] || !raw) return nullptr;
    UIView *view = (__bridge UIView *)raw;
    UIWindow *window = view.window;
    if (!window || window.hidden || window.alpha <= 0 ||
        !window.windowScene || window.windowScene.activationState != UISceneActivationStateForegroundActive) return nullptr;
    for (UIView *ancestor = view; ancestor; ancestor = ancestor.superview) {
        if (ancestor.hidden || ancestor.alpha <= 0) return nullptr;
    }
    UIViewController *controller = window.rootViewController;
    if (!controller || controller.viewIfLoaded.window != window) return nullptr;
    while (controller.presentedViewController) {
        UIViewController *next = controller.presentedViewController;
        if (next.isBeingDismissed || next.isBeingPresented || next.viewIfLoaded.window != window) return nullptr;
        controller = next;
    }
    if (controller.isBeingDismissed || controller.isBeingPresented) return nullptr;
    return (__bridge void *)controller;
}
