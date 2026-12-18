//! Menu-bar icon. A click toggles the panel; closing the panel leaves this running.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSImage, NSScreen, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSString};

struct TargetIvars {
    toggle: Arc<AtomicBool>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    struct StatusTarget;

    unsafe impl NSObjectProtocol for StatusTarget {}

    impl StatusTarget {
        #[unsafe(method(toggle:))]
        fn toggle(&self, _sender: Option<&AnyObject>) {
            self.ivars().toggle.store(true, Ordering::Release);
        }
    }
);

impl StatusTarget {
    fn new(mtm: MainThreadMarker, toggle: Arc<AtomicBool>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars { toggle });
        unsafe { msg_send![super(this), init] }
    }
}

fn status_image() -> Option<Retained<NSImage>> {
    let exe = std::env::current_exe().ok()?;
    let icon = exe
        .parent()?
        .parent()?
        .join("Resources")
        .join("MenuBarIcon.png");
    if !icon.exists() {
        return None;
    }
    let path = NSString::from_str(&icon.to_string_lossy());
    let image = NSImage::initWithContentsOfFile(NSImage::alloc(), &path)?;
    image.setTemplate(true);
    Some(image)
}

pub struct MenuBar {
    item: Retained<NSStatusItem>,
    _target: Retained<StatusTarget>,
    toggle: Arc<AtomicBool>,
    mtm: MainThreadMarker,
}

impl MenuBar {
    pub fn install() -> Option<Self> {
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("gainlet: menu bar icon needs the main thread");
            return None;
        };
        let toggle = Arc::new(AtomicBool::new(false));
        let target = StatusTarget::new(mtm, Arc::clone(&toggle));

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let Some(button) = item.button(mtm) else {
            eprintln!("gainlet: status item has no button");
            return None;
        };
        if let Some(image) = status_image() {
            image.setSize(objc2_foundation::NSSize::new(18.0, 18.0));
            unsafe {
                let _: () = msg_send![&*button, setImage: &*image];
            }
        } else {
            unsafe {
                let _: () = msg_send![&*button, setTitle: &*NSString::from_str("G")];
            }
        }
        unsafe {
            let _: () = msg_send![&*button, setTarget: &*target];
            let _: () = msg_send![&*button, setAction: sel!(toggle:)];
        }

        let app = NSApplication::sharedApplication(mtm);
        let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        Some(Self {
            item,
            _target: target,
            toggle,
            mtm,
        })
    }

    /// `true` once per click on the icon.
    pub fn take_click(&self) -> bool {
        self.toggle.swap(false, Ordering::AcqRel)
    }

    pub fn activate(&self) {
        NSApplication::sharedApplication(self.mtm).activate();
    }

    /// Top-left origin, in screen points, for a panel of `panel_width` sitting under the icon.
    pub fn panel_origin(&self, panel_width: f32) -> Option<(f32, f32)> {
        let button = self.item.button(self.mtm)?;
        let window = button.window()?;
        let frame = window.frame();
        let screen = window.screen().or_else(|| NSScreen::mainScreen(self.mtm))?;
        let screen = screen.frame();
        let screen_w = screen.size.width as f32;
        let screen_h = screen.size.height as f32;
        let icon_right = frame.origin.x as f32 + frame.size.width as f32;
        let max_x = (screen_w - panel_width - 8.0).max(8.0);
        let x = (icon_right - panel_width).clamp(8.0, max_x);
        let y = (screen_h - frame.origin.y as f32).max(0.0);
        Some((x, y))
    }
}
