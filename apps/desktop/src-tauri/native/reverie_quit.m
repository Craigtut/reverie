// AppKit's standard menu, Cmd-Q and system Quit send terminate: directly.
// Tao currently exposes only applicationWillTerminate:, which is too late
// to let the user cancel. Supply just the missing delegate method.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <stdbool.h>

typedef bool (*ReverieShouldQuit)(void);
static ReverieShouldQuit shouldQuit;

static NSApplicationTerminateReply decideTermination(id self, SEL cmd, NSApplication *app) {
    (void)self;
    (void)cmd;
    (void)app;
    return shouldQuit() ? NSTerminateNow : NSTerminateCancel;
}

bool reverie_install_quit_handler(ReverieShouldQuit callback) {
    id<NSApplicationDelegate> delegate = NSApp.delegate;
    if (!delegate || ![NSThread isMainThread]) return false;
    SEL selector = @selector(applicationShouldTerminate:);
    // Never replace a decision supplied by the platform runtime.
    if ([delegate respondsToSelector:selector]) return false;
    struct objc_method_description method =
        protocol_getMethodDescription(@protocol(NSApplicationDelegate), selector, NO, YES);
    if (!method.types || !class_addMethod(object_getClass(delegate), selector,
                                         (IMP)decideTermination, method.types)) return false;
    shouldQuit = callback;
    // AppKit caches which optional methods the delegate implements.
    NSApp.delegate = nil;
    NSApp.delegate = delegate;
    return true;
}
