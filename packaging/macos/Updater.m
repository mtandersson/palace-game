#import <AppKit/AppKit.h>
#import <Sparkle/Sparkle.h>

// Called on the main thread once Miniquad has created the application menu.
void palace_start_updates(void) {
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

// Hosted runners lack accelerated OpenGL. Create the app menu without a GL view.
void palace_test_updates(void) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        NSMenu *bar = [NSMenu new];
        NSMenuItem *item = [NSMenuItem new];
        item.submenu = [NSMenu new];
        [bar addItem:item];
        app.mainMenu = bar;
        [app finishLaunching];
        palace_start_updates();
        exit(EXIT_FAILURE);
    }
}
