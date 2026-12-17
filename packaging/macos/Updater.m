#import <AppKit/AppKit.h>
#import <Sparkle/Sparkle.h>

// Miniquad owns NSApplication and its delegate. Attach after it creates the menu.
@interface PalaceUpdates : NSObject
@end

@implementation PalaceUpdates
+ (void)load {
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
        exit(started && check.target && controller.updater.automaticallyChecksForUpdates
             ? EXIT_SUCCESS : EXIT_FAILURE);
    }
}
@end
