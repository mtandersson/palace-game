#import <AppKit/AppKit.h>
#import <Sparkle/Sparkle.h>

// Miniquad owns NSApplication and its delegate. Attach after it creates the menu.
@interface PalaceUpdates : NSObject
@end

@implementation PalaceUpdates
+ (void)observeLaunch {
    @autoreleasepool {
        [NSNotificationCenter.defaultCenter addObserver:self
                                              selector:@selector(start:)
                                                  name:NSApplicationDidFinishLaunchingNotification
                                                object:nil];
    }
}

+ (void)start:(NSNotification *)notification {
    static SPUStandardUpdaterController *controller;
    controller = [[SPUStandardUpdaterController alloc] initWithStartingUpdater:NO
                                                             updaterDelegate:nil
                                                          userDriverDelegate:nil];
    NSError *error = nil;
    BOOL started = [controller.updater startUpdater:&error];
    if (!started) NSLog(@"Could not start Palace updater: %@", error);

    NSMenu *menu = [NSApp.mainMenu itemAtIndex:0].submenu;
    NSMenuItem *check = [menu insertItemWithTitle:@"Check for Updates…"
                                           action:@selector(checkForUpdates:)
                                    keyEquivalent:@"" atIndex:0];
    check.target = controller;
    // The smoke test exits before Sparkle schedules network activity.
    if ([NSProcessInfo.processInfo.arguments containsObject:@"--test-updater"]) {
        fprintf(stderr, "Sparkle started=%d menu=%d automatic=%d error=%s\n",
                started, check.target != nil, controller.updater.automaticallyChecksForUpdates,
                error ? error.description.UTF8String : "none");
        exit(started && check.target && controller.updater.automaticallyChecksForUpdates
             ? EXIT_SUCCESS : EXIT_FAILURE);
    }
}
@end

// Hosted runners lack accelerated OpenGL. Exercise the same launch notification
// and app menu in the packaged executable before Miniquad creates its GL view.
__attribute__((constructor))
static void setupPalaceUpdates(void) {
    @autoreleasepool {
        [PalaceUpdates observeLaunch];
        if (![NSProcessInfo.processInfo.arguments containsObject:@"--test-updater"]) return;
        NSApplication *app = [NSApplication sharedApplication];
        NSMenu *bar = [NSMenu new];
        NSMenuItem *item = [NSMenuItem new];
        item.submenu = [NSMenu new];
        [bar addItem:item];
        app.mainMenu = bar;
        [app finishLaunching];
        // The launch observer must have run and exited with its result.
        fprintf(stderr, "Missing application launch notification\n");
        exit(EXIT_FAILURE);
    }
}
