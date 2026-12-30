//! Starts Sparkle, which keeps the packaged macOS app up to date. Talks to
//! AppKit and Sparkle by name, so that building needs neither one's headers.
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
use std::ffi::{c_char, CStr};
use std::ptr::null_mut;

type Object = Retained<AnyObject>;

fn string(text: &CStr) -> Object {
    // SAFETY: NSString copies the terminated UTF-8 text.
    unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
}

/// Adds "Check for Updates…" to the application menu and starts checking.
/// Call it on the main thread, once Miniquad has created that menu.
pub fn start() {
    // SAFETY: the selectors and types are those of AppKit's and Sparkle's
    // headers. Every caller is on the main thread.
    unsafe {
        let blank: Allocated<AnyObject> = msg_send![class!(SPUStandardUpdaterController), alloc];
        let nil = null_mut::<AnyObject>();
        let controller: Object = msg_send![blank, initWithStartingUpdater: false, updaterDelegate: nil, userDriverDelegate: nil];
        let updater: Object = msg_send![&controller, updater];
        let mut error = nil;
        let started: bool = msg_send![&updater, startUpdater: &mut error];
        let reason = if error.is_null() {
            "none".into()
        } else {
            let description: Object = msg_send![error, description];
            let text: *const c_char = msg_send![&description, UTF8String];
            CStr::from_ptr(text).to_string_lossy().into_owned()
        };
        if !started {
            eprintln!("Could not start Palace updater: {reason}");
        }

        let app: Object = msg_send![class!(NSApplication), sharedApplication];
        let bar: Object = msg_send![&app, mainMenu];
        let first: Object = msg_send![&bar, itemAtIndex: 0isize];
        let menu: Object = msg_send![&first, submenu];
        let check: Object = msg_send![
            &menu,
            insertItemWithTitle: &*string(c"Check for Updates…"),
            action: sel!(checkForUpdates:),
            keyEquivalent: &*string(c""),
            atIndex: 0isize,
        ];
        let _: () = msg_send![&check, setTarget: &*controller];
        // The smoke test exits before Sparkle schedules network activity.
        if testing() {
            let target: Option<Object> = msg_send![&check, target];
            let automatic: bool = msg_send![&updater, automaticallyChecksForUpdates];
            eprintln!("Sparkle started={started} menu={} automatic={automatic} error={reason}", target.is_some());
            std::process::exit(i32::from(!(started && target.is_some() && automatic)));
        }
        // The menu item does not own its target.
        std::mem::forget(controller);
    }
}

pub fn testing() -> bool {
    std::env::args_os().any(|arg| arg == "--test-updater")
}

/// Hosted runners lack accelerated OpenGL. Create the app menu without a GL
/// view and exit with the result.
pub fn test() -> ! {
    // SAFETY: as in `start`; this runs on the main thread before graphics.
    unsafe {
        let app: Object = msg_send![class!(NSApplication), sharedApplication];
        let bar: Object = msg_send![class!(NSMenu), new];
        let item: Object = msg_send![class!(NSMenuItem), new];
        let menu: Object = msg_send![class!(NSMenu), new];
        let _: () = msg_send![&item, setSubmenu: &*menu];
        let _: () = msg_send![&bar, addItem: &*item];
        let _: () = msg_send![&app, setMainMenu: &*bar];
        let _: () = msg_send![&app, finishLaunching];
    }
    start();
    std::process::exit(1)
}
