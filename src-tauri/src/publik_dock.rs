//! "Report a Bug" in the Dock menu of a Mac (right click on the app's icon). For egui (winit) and
//! Tauri (tao) apps: both make the app's delegate, and this file adds two methods to its class.
//! It needs only the crate `objc2`, which is in the build of these apps already.

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{class, ffi, msg_send, sel};
use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};
use std::sync::OnceLock;

static MENU: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());
static OPEN: OnceLock<fn()> = OnceLock::new();

extern "C-unwind" fn dock_menu(_: &AnyObject, _: Sel, _app: *mut AnyObject) -> *mut AnyObject {
    MENU.load(SeqCst)
}

extern "C-unwind" fn pressed(_: &AnyObject, _: Sel, _item: *mut AnyObject) {
    if let Some(open) = OPEN.get() {
        open();
    }
}

/// Call it once on the main thread, when the window is there. False: the app has a Dock menu already.
pub fn install(open: fn()) -> bool {
    // SAFETY: the types of the two functions agree with their encodings. The menu stays for the
    // whole life of the app. AppKit is used on the main thread only.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        let Some(object) = delegate.as_ref() else { return false };
        let class = object.class() as *const AnyClass as *mut AnyClass;
        let menu_fn = std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> *mut AnyObject, Imp>(dock_menu);
        let press_fn = std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject), Imp>(pressed);
        if OPEN.set(open).is_err() || !ffi::class_addMethod(class, sel!(applicationDockMenu:), menu_fn, c"@@:@".as_ptr()).as_bool() {
            return false;
        }
        ffi::class_addMethod(class, sel!(publikReportABug:), press_fn, c"v@:@".as_ptr());
        let text = |t: &std::ffi::CStr| -> *mut AnyObject { msg_send![class!(NSString), stringWithUTF8String: t.as_ptr()] };
        let menu: *mut AnyObject = msg_send![class!(NSMenu), new];
        let item: *mut AnyObject = msg_send![menu, addItemWithTitle: text(c"Report a Bug"), action: sel!(publikReportABug:), keyEquivalent: text(c"")];
        let _: () = msg_send![item, setTarget: delegate];
        MENU.store(menu, SeqCst);
        let _: () = msg_send![app, setDelegate: delegate]; // AppKit looks at the methods again
        true
    }
}
