//! Native AppKit window. Controls, type, and accent color come from macOS.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSBackingStoreType, NSBezelStyle, NSButton, NSColor, NSControl,
    NSEvent, NSFont, NSGlassEffectView, NSGlassEffectViewStyle, NSImage, NSImageScaling,
    NSImageView, NSLayoutAttribute, NSLayoutConstraintOrientation, NSLayoutPriorityDefaultLow,
    NSLayoutPriorityRequired, NSPopUpButton, NSPopUpMenuWindowLevel, NSScreen, NSScrollView,
    NSSlider, NSStackView, NSStackViewDistribution, NSStackViewGravity, NSStatusWindowLevel,
    NSTextAlignment, NSTextField, NSTitlebarSeparatorStyle, NSUserInterfaceLayoutOrientation,
    NSView, NSWindow, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    MainThreadMarker, NSEdgeInsets, NSObject, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect,
    NSSize, NSString, NSTimer, ns_string,
};

use crate::eq::{EqCurve, PRESETS, band_label, preset_label};
use crate::menu_bar::MenuBar;
use crate::model::{DeviceInfo, Snapshot};
use crate::update::{UpdateNotice, UpdateState, Updater, VERSION};

const TAG_OUTPUT: isize = 1;
const TAG_BALANCE: isize = 2;
const TAG_INPUT: isize = 3;
const TAG_ALERTS: isize = 4;
const TAG_OUTPUT_DEVICE: isize = 11;
const TAG_INPUT_DEVICE: isize = 13;
const TAG_ALERTS_DEVICE: isize = 14;
const TAG_MUTE: isize = 15;
const TAG_FOLLOW_NEW: isize = 16;
const TAG_FOLLOW_NEW_INPUT: isize = 17;
const TAG_QUIT: isize = 50;
const TAG_UPDATE: isize = 51;
const TAG_MANAGE_APPS: isize = 52;
const TAG_APP_GAIN: isize = 1000;
const TAG_APP_REDIRECT: isize = 2000;
const TAG_APP_INPUT: isize = 7000;
const TAG_APP_FAVORITE: isize = 3000;
const TAG_EQ_PRESET: isize = 60;
const TAG_EQ_BAND: isize = 70;
const TAG_APP_INHERIT: isize = 4000;
const TAG_APP_EQ_PRESET: isize = 5000;
const TAG_APP_EQ_BAND: isize = 6000;

#[allow(dead_code)]
struct AppRowUi {
    key: String,
    star: Retained<NSButton>,
    speaker: Retained<NSImageView>,
    slider: Retained<NSSlider>,
    percent: Retained<NSTextField>,
    redirect: Retained<NSPopUpButton>,
    input_redirect: Retained<NSPopUpButton>,
    inherit: Retained<NSButton>,
    eq_preset: Retained<NSPopUpButton>,
    eq_sliders: Vec<Retained<NSSlider>>,
    eq_row: Retained<NSStackView>,
    row: Retained<NSStackView>,
}

struct Parts {
    output_slider: Retained<NSSlider>,
    output_percent: Retained<NSTextField>,
    output_devices: Retained<NSPopUpButton>,
    mute: Retained<NSButton>,
    follow_new: Retained<NSButton>,
    follow_new_input: Retained<NSButton>,
    balance_slider: Retained<NSSlider>,
    balance_value: Retained<NSTextField>,
    input_slider: Retained<NSSlider>,
    input_percent: Retained<NSTextField>,
    input_devices: Retained<NSPopUpButton>,
    alerts_slider: Retained<NSSlider>,
    alerts_percent: Retained<NSTextField>,
    alerts_devices: Retained<NSPopUpButton>,
    eq_preset: Retained<NSPopUpButton>,
    eq_sliders: Vec<Retained<NSSlider>>,
    apps: Retained<NSStackView>,
    status: Retained<NSTextField>,
    update_button: Retained<NSButton>,
    window: Retained<NSWindow>,
}

struct Ivars {
    engine: RefCell<crate::engine::Engine>,
    updater: RefCell<Updater>,
    menu: RefCell<Option<MenuBar>>,
    suppress: Cell<bool>,
    quitting: Cell<bool>,
    parts: OnceCell<Parts>,
    rows: RefCell<Vec<AppRowUi>>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSWindowDelegate for Controller {
        #[unsafe(method(windowShouldClose:))]
        fn windowShouldClose(&self, _sender: &NSWindow) -> bool {
            if self.ivars().quitting.get() {
                true
            } else {
                self.parts().window.orderOut(None);
                false
            }
        }
    }

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: Option<&NSTimer>) {
            self.on_tick();
        }

        #[unsafe(method(controlChanged:))]
        fn control_changed(&self, sender: &NSControl) {
            if self.ivars().suppress.get() {
                return;
            }
            let tag = sender.tag();
            let value = if is_popup_tag(tag) {
                let index: isize = unsafe { msg_send![sender, indexOfSelectedItem] };
                index as f64
            } else {
                sender.doubleValue()
            };
            self.on_control(tag, value);
        }
    }
);

impl Controller {
    fn new(mtm: MainThreadMarker, menu: MenuBar) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            engine: RefCell::new(crate::engine::Engine::new()),
            updater: RefCell::new(Updater::new()),
            menu: RefCell::new(Some(menu)),
            suppress: Cell::new(false),
            quitting: Cell::new(false),
            parts: OnceCell::new(),
            rows: RefCell::new(Vec::new()),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.build(mtm);
        this
    }

    fn build(&self, mtm: MainThreadMarker) {
        let target: &AnyObject = self;
        let output_slider = slider(mtm, 0.0, 100.0, TAG_OUTPUT, target);
        let output_percent = percent_label(mtm);
        let output_devices = popup(mtm, TAG_OUTPUT_DEVICE, target);
        let mute = checkbox(mtm, "Mute", TAG_MUTE, target);
        let follow_new = checkbox(mtm, "Switch to new output", TAG_FOLLOW_NEW, target);
        let follow_new_input = checkbox(mtm, "Switch to new input", TAG_FOLLOW_NEW_INPUT, target);
        let balance_slider = slider(mtm, 0.0, 100.0, TAG_BALANCE, target);
        let balance_value = balance_label(mtm);
        let input_slider = slider(mtm, 0.0, 100.0, TAG_INPUT, target);
        let input_percent = percent_label(mtm);
        let input_devices = popup(mtm, TAG_INPUT_DEVICE, target);
        let alerts_slider = slider(mtm, 0.0, 100.0, TAG_ALERTS, target);
        let alerts_percent = percent_label(mtm);
        let alerts_devices = popup(mtm, TAG_ALERTS_DEVICE, target);
        let apps =
            NSStackView::stackViewWithViews(&objc2_foundation::NSArray::from_slice(&[]), mtm);
        apps.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        apps.setAlignment(NSLayoutAttribute::Leading);
        apps.setSpacing(2.0);
        apps.setDistribution(NSStackViewDistribution::Fill);
        apps.setDetachesHiddenViews(true);

        let root =
            NSStackView::stackViewWithViews(&objc2_foundation::NSArray::from_slice(&[]), mtm);
        root.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        root.setAlignment(NSLayoutAttribute::Leading);
        root.setSpacing(8.0);
        root.setDistribution(NSStackViewDistribution::GravityAreas);
        let margin = 20.0;
        root.setEdgeInsets(NSEdgeInsets {
            top: margin,
            left: margin,
            bottom: margin,
            right: margin,
        });
        root.setContentHuggingPriority_forOrientation(
            NSLayoutPriorityRequired,
            NSLayoutConstraintOrientation::Vertical,
        );
        apps.setContentHuggingPriority_forOrientation(
            NSLayoutPriorityRequired,
            NSLayoutConstraintOrientation::Vertical,
        );

        let status = secondary_label(mtm, "");
        let update_button = push_button(mtm, "Check for Updates", TAG_UPDATE, target);
        let quit = push_button(mtm, "Quit", TAG_QUIT, target);
        keep_compact(&update_button);
        keep_compact(&quit);
        let header = row(
            mtm,
            vec![
                stretch(status.clone()),
                view_box(update_button.clone()),
                view_box(quit),
            ],
        );
        header.setContentHuggingPriority_forOrientation(
            1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        root.addView_inGravity(&*header, NSStackViewGravity::Top);
        header
            .widthAnchor()
            .constraintEqualToAnchor_constant(&root.widthAnchor(), -(margin * 2.0))
            .setActive(true);
        root.addView_inGravity(&*heading(mtm, "System"), NSStackViewGravity::Top);
        root.addView_inGravity(
            &*row(
                mtm,
                vec![
                    as_view(label_box(mtm, "Output")),
                    view_box(output_slider.clone()),
                    view_box(output_percent.clone()),
                    view_box(mute.clone()),
                    view_box(output_devices.clone()),
                ],
            ),
            NSStackViewGravity::Top,
        );
        root.addView_inGravity(
            &*row(mtm, vec![view_box(follow_new.clone())]),
            NSStackViewGravity::Top,
        );
        root.addView_inGravity(
            &*row(
                mtm,
                vec![
                    as_view(label_box(mtm, "Balance")),
                    as_view(fixed_label(mtm, "L")),
                    view_box(balance_slider.clone()),
                    as_view(fixed_label(mtm, "R")),
                    view_box(balance_value.clone()),
                ],
            ),
            NSStackViewGravity::Top,
        );
        root.addView_inGravity(
            &*row(
                mtm,
                vec![
                    as_view(label_box(mtm, "Input")),
                    view_box(input_slider.clone()),
                    view_box(input_percent.clone()),
                    view_box(input_devices.clone()),
                ],
            ),
            NSStackViewGravity::Top,
        );
        root.addView_inGravity(
            &*row(mtm, vec![view_box(follow_new_input.clone())]),
            NSStackViewGravity::Top,
        );
        root.addView_inGravity(
            &*row(
                mtm,
                vec![
                    as_view(label_box(mtm, "Alerts")),
                    view_box(alerts_slider.clone()),
                    view_box(alerts_percent.clone()),
                    view_box(alerts_devices.clone()),
                ],
            ),
            NSStackViewGravity::Top,
        );
        let (eq_preset, eq_sliders, eq_strip) = eq_strip(mtm, TAG_EQ_PRESET, TAG_EQ_BAND, target);
        root.addView_inGravity(&*heading(mtm, "Equalizer"), NSStackViewGravity::Top);
        root.addView_inGravity(&*eq_strip, NSStackViewGravity::Top);
        root.addView_inGravity(&*heading(mtm, "Applications"), NSStackViewGravity::Top);
        root.addView_inGravity(&*apps, NSStackViewGravity::Top);

        let footnote = secondary_label(mtm, &format!("Gainlet {VERSION}"));

        let scroll: Retained<NSScrollView> =
            unsafe { msg_send![NSScrollView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        scroll.setAutohidesScrollers(true);
        if liquid_glass_available() {
            scroll.contentView().setDrawsBackground(false);
        }
        unsafe {
            let _: () = msg_send![&*root, setTranslatesAutoresizingMaskIntoConstraints: false];
        }
        scroll.setDocumentView(Some(&*root));
        let clip = scroll.contentView();
        root.topAnchor()
            .constraintEqualToAnchor(&clip.topAnchor())
            .setActive(true);
        root.leadingAnchor()
            .constraintEqualToAnchor(&clip.leadingAnchor())
            .setActive(true);
        root.trailingAnchor()
            .constraintEqualToAnchor(&clip.trailingAnchor())
            .setActive(true);
        let bottom = root
            .bottomAnchor()
            .constraintEqualToAnchor(&clip.bottomAnchor());
        bottom.setPriority(NSLayoutPriorityDefaultLow);
        bottom.setActive(true);

        let mut style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        if liquid_glass_available() {
            style |= NSWindowStyleMask::FullSizeContentView;
        }
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(980.0, 600.0)),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Gainlet"));
        window.setLevel(NSStatusWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::MoveToActiveSpace
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        window.setHidesOnDeactivate(false);
        window.setDelegate(Some(ProtocolObject::from_ref(self)));
        let content = window.contentView().expect("window content");
        let host: Retained<NSView> = if liquid_glass_available() {
            mount_liquid_glass(mtm, &window, &content)
        } else {
            content.clone()
        };
        unsafe {
            let _: () = msg_send![&*scroll, setTranslatesAutoresizingMaskIntoConstraints: false];
            let _: () = msg_send![&*footnote, setTranslatesAutoresizingMaskIntoConstraints: false];
        }
        host.addSubview(&scroll);
        host.addSubview(&footnote);
        scroll
            .leadingAnchor()
            .constraintEqualToAnchor(&host.leadingAnchor())
            .setActive(true);
        scroll
            .trailingAnchor()
            .constraintEqualToAnchor(&host.trailingAnchor())
            .setActive(true);
        scroll
            .bottomAnchor()
            .constraintEqualToAnchor_constant(&footnote.topAnchor(), -4.0)
            .setActive(true);
        footnote
            .leadingAnchor()
            .constraintEqualToAnchor_constant(&host.leadingAnchor(), margin)
            .setActive(true);
        if liquid_glass_available() {
            let guide = content.safeAreaLayoutGuide();
            scroll
                .topAnchor()
                .constraintEqualToAnchor(&guide.topAnchor())
                .setActive(true);
            footnote
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&guide.bottomAnchor(), -12.0)
                .setActive(true);
        } else {
            scroll
                .topAnchor()
                .constraintEqualToAnchor(&host.topAnchor())
                .setActive(true);
            footnote
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&host.bottomAnchor(), -12.0)
                .setActive(true);
        }
        window.center();

        self.ivars()
            .parts
            .set(Parts {
                output_slider,
                output_percent,
                output_devices,
                mute,
                follow_new,
                follow_new_input,
                balance_slider,
                balance_value,
                input_slider,
                input_percent,
                input_devices,
                alerts_slider,
                alerts_percent,
                alerts_devices,
                eq_preset,
                eq_sliders,
                apps,
                status,
                update_button,
                window,
            })
            .ok();

        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                0.4,
                self,
                sel!(tick:),
                None,
                true,
            );
        }
        self.sync();
        self.show();
    }

    fn parts(&self) -> &Parts {
        self.ivars().parts.get().expect("ui is built")
    }

    fn show(&self) {
        let window = &self.parts().window;
        if let Some(menu) = self.ivars().menu.borrow().as_ref() {
            if let Some((x, top)) = menu.panel_origin(window.frame().size.width as f32) {
                let screen = window.screen().or_else(|| NSScreen::mainScreen(self.mtm()));
                if let Some(screen) = screen {
                    let y =
                        screen.frame().size.height - f64::from(top) - window.frame().size.height;
                    window.setFrameOrigin(NSPoint::new(f64::from(x), y));
                }
            }
        }
        window.orderFrontRegardless();
        window.makeKeyAndOrderFront(None);
        NSApplication::sharedApplication(self.mtm()).activate();
    }

    fn on_tick(&self) {
        {
            let mut engine = self.ivars().engine.borrow_mut();
            engine.refresh_if_due();
            engine.prune_removed(app_still_installed);
        }
        {
            let mut updater = self.ivars().updater.borrow_mut();
            updater.check_if_due();
            updater.poll();
        }
        let install = {
            let mut updater = self.ivars().updater.borrow_mut();
            updater.poll();
            if updater.ready() {
                updater.begin_install().ok()
            } else {
                None
            }
        };
        if install.is_some() {
            self.ivars().quitting.set(true);
            NSApplication::sharedApplication(self.mtm()).terminate(None);
            return;
        }
        let clicked = self
            .ivars()
            .menu
            .borrow()
            .as_ref()
            .is_some_and(|menu| menu.take_click());
        if clicked {
            let window = &self.parts().window;
            // A status-item click resigns key before this timer runs, so a
            // visible panel closes even when it is no longer the key window.
            if window.isVisible() {
                window.orderOut(None);
            } else {
                self.show();
            }
        }
        self.sync();
        self.present_notice();
        self.sync();
    }

    fn on_control(&self, tag: isize, value: f64) {
        if tag == TAG_QUIT {
            self.ivars().quitting.set(true);
            NSApplication::sharedApplication(self.mtm()).terminate(None);
            return;
        }
        if tag == TAG_UPDATE {
            let mut updater = self.ivars().updater.borrow_mut();
            match updater.state() {
                UpdateState::Available(_)
                | UpdateState::Failed {
                    release: Some(_), ..
                } => updater.start_download(),
                UpdateState::Checking | UpdateState::Downloading(_) => {}
                _ => updater.check(true),
            }
            return;
        }
        if tag == TAG_MANAGE_APPS {
            self.manage_apps();
            return;
        }
        if tag == TAG_FOLLOW_NEW {
            self.ivars()
                .engine
                .borrow_mut()
                .set_follow_new_output(value >= 0.5);
            return;
        }
        if tag == TAG_FOLLOW_NEW_INPUT {
            self.ivars()
                .engine
                .borrow_mut()
                .set_follow_new_input(value >= 0.5);
            return;
        }
        if tag == TAG_MUTE {
            let on = self.parts().mute.state() == 1;
            self.ivars().engine.borrow_mut().set_output_muted(on);
            return;
        }
        let mut engine = self.ivars().engine.borrow_mut();
        match tag {
            TAG_OUTPUT => engine.set_output_volume((value / 100.0) as f32),
            TAG_BALANCE => engine.set_balance((value / 100.0) as f32),
            TAG_INPUT => engine.set_input_volume((value / 100.0) as f32),
            TAG_ALERTS => engine.set_effects_volume((value / 100.0) as f32),
            TAG_OUTPUT_DEVICE => {
                if let Some(id) = device_id(&engine.snapshot().output_devices, value as isize) {
                    engine.set_output_device(id);
                }
            }
            TAG_INPUT_DEVICE => {
                if let Some(id) = device_id(&engine.snapshot().input_devices, value as isize) {
                    engine.set_input_device(id);
                }
            }
            TAG_ALERTS_DEVICE => {
                if let Some(id) = device_id(&engine.snapshot().effects_devices, value as isize) {
                    engine.set_effects_device(id);
                }
            }
            TAG_EQ_PRESET => {
                if let Some(id) = preset_id(value as isize) {
                    engine.set_general_preset(id);
                }
            }
            tag if (TAG_EQ_BAND..TAG_EQ_BAND + 10).contains(&tag) => {
                engine.set_general_band((tag - TAG_EQ_BAND) as usize, value as f32);
            }
            tag if (TAG_APP_INHERIT..TAG_APP_EQ_PRESET).contains(&tag) => {
                let index = (tag - TAG_APP_INHERIT) as usize;
                if let Some(key) = engine.snapshot().apps.get(index).map(|app| app.key.clone()) {
                    engine.set_app_inherit(&key, value >= 0.5);
                }
            }
            tag if (TAG_APP_EQ_PRESET..TAG_APP_EQ_BAND).contains(&tag) => {
                let index = (tag - TAG_APP_EQ_PRESET) as usize;
                if let Some(id) = preset_id(value as isize) {
                    if let Some(key) = engine.snapshot().apps.get(index).map(|app| app.key.clone())
                    {
                        engine.set_app_preset(&key, id);
                    }
                }
            }
            tag if (TAG_APP_EQ_BAND..TAG_APP_EQ_BAND + 1000).contains(&tag) => {
                let offset = (tag - TAG_APP_EQ_BAND) as usize;
                let index = offset / 10;
                let band = offset % 10;
                if let Some(key) = engine.snapshot().apps.get(index).map(|app| app.key.clone()) {
                    engine.set_app_band(&key, band, value as f32);
                }
            }
            tag if (TAG_APP_GAIN..TAG_APP_REDIRECT).contains(&tag) => {
                let index = (tag - TAG_APP_GAIN) as usize;
                if let Some(key) = engine.snapshot().apps.get(index).map(|app| app.key.clone()) {
                    engine.set_app_gain(&key, (value / 100.0) as f32);
                }
            }
            tag if (TAG_APP_REDIRECT..TAG_APP_FAVORITE).contains(&tag) => {
                let index = (tag - TAG_APP_REDIRECT) as usize;
                let choice = value as usize;
                if let Some(key) = engine.snapshot().apps.get(index).map(|app| app.key.clone()) {
                    let redirect = if choice == 0 {
                        None
                    } else {
                        engine
                            .snapshot()
                            .output_devices
                            .get(choice - 1)
                            .map(|device| device.uid.clone())
                    };
                    engine.set_app_redirect(&key, redirect);
                }
            }
            tag if (TAG_APP_INPUT..TAG_APP_INPUT + 1000).contains(&tag) => {
                let index = (tag - TAG_APP_INPUT) as usize;
                let choice = value as usize;
                if let Some(key) = engine.snapshot().apps.get(index).map(|app| app.key.clone()) {
                    let input = if choice == 0 {
                        None
                    } else {
                        engine
                            .snapshot()
                            .input_devices
                            .get(choice - 1)
                            .map(|device| device.uid.clone())
                    };
                    engine.set_app_input(&key, input);
                }
            }
            tag if tag >= TAG_APP_FAVORITE => {
                let index = (tag - TAG_APP_FAVORITE) as usize;
                if let Some(app) = engine.snapshot().apps.get(index) {
                    let key = app.key.clone();
                    let favorite = !app.favorite;
                    engine.set_favorite(&key, favorite);
                }
            }
            _ => {}
        }
    }

    fn sync(&self) {
        let snapshot = self.ivars().engine.borrow().snapshot().clone();
        let dragging = NSEvent::pressedMouseButtons() != 0;
        let parts = self.parts();
        self.ivars().suppress.set(true);
        set_slider(
            &parts.output_slider,
            snapshot.output_volume * 100.0,
            dragging,
        );
        set_text(
            &parts.output_percent,
            &format!("{:.0}%", snapshot.output_volume * 100.0),
        );
        parts
            .mute
            .setState(if snapshot.output_muted { 1 } else { 0 });
        parts
            .follow_new
            .setState(if snapshot.follow_new_output { 1 } else { 0 });
        parts
            .follow_new_input
            .setState(if snapshot.follow_new_input { 1 } else { 0 });
        fill_popup(
            &parts.output_devices,
            &snapshot.output_devices,
            snapshot.output_device,
            dragging,
        );
        if snapshot.balance_supported {
            set_slider(&parts.balance_slider, snapshot.balance * 100.0, dragging);
            set_text(&parts.balance_value, &balance_text(snapshot.balance));
            parts.balance_slider.setHidden(false);
        }
        if let Some(volume) = snapshot.input_volume {
            set_enabled(&parts.input_slider, true);
            set_slider(&parts.input_slider, volume * 100.0, dragging);
            set_text(&parts.input_percent, &format!("{:.0}%", volume * 100.0));
        } else {
            set_enabled(&parts.input_slider, false);
            set_text(&parts.input_percent, "—");
        }
        fill_popup(
            &parts.input_devices,
            &snapshot.input_devices,
            snapshot.input_device,
            dragging,
        );
        set_slider(
            &parts.alerts_slider,
            snapshot.effects_volume * 100.0,
            dragging,
        );
        set_text(
            &parts.alerts_percent,
            &format!("{:.0}%", snapshot.effects_volume * 100.0),
        );
        fill_popup(
            &parts.alerts_devices,
            &snapshot.effects_devices,
            snapshot.effects_device,
            dragging,
        );
        set_text(&parts.status, &snapshot.status);
        if !dragging {
            select_preset(&parts.eq_preset, &snapshot.general_preset);
            for (band, slider) in parts.eq_sliders.iter().enumerate() {
                set_slider(slider, snapshot.general_bands[band], false);
            }
        }
        self.sync_update();
        self.sync_apps(&snapshot, dragging);
        self.ivars().suppress.set(false);
    }

    fn sync_update(&self) {
        let updater = self.ivars().updater.borrow();
        let button = &self.parts().update_button;
        match updater.state() {
            UpdateState::Available(release) => {
                button.setTitle(&NSString::from_str(&format!("Update {}", release.version)));
                button.setHidden(false);
                set_enabled(button, true);
            }
            UpdateState::Downloading(_) => {
                button.setTitle(ns_string!("Downloading…"));
                button.setHidden(false);
                set_enabled(button, false);
            }
            UpdateState::Checking => {
                button.setTitle(ns_string!("Checking…"));
                button.setHidden(false);
                set_enabled(button, false);
            }
            UpdateState::Failed {
                release: Some(_), ..
            } => {
                button.setTitle(ns_string!("Retry Update"));
                button.setHidden(false);
                set_enabled(button, true);
            }
            UpdateState::Idle | UpdateState::Failed { release: None, .. } => {
                button.setTitle(ns_string!("Check for Updates"));
                button.setHidden(false);
                set_enabled(button, true);
            }
        }
    }

    fn present_notice(&self) {
        let notice = self.ivars().updater.borrow_mut().take_notice();
        match notice {
            Some(UpdateNotice::Available(release)) => {
                if self.ask_to_update(&release.version) {
                    self.ivars().updater.borrow_mut().start_download();
                }
            }
            Some(UpdateNotice::UpToDate) => self.tell(
                "Gainlet is up to date",
                &format!("Version {VERSION} is the latest release on GitHub."),
            ),
            Some(UpdateNotice::Error(message)) => {
                self.tell("Couldn't check for updates", &message);
            }
            None => {}
        }
    }

    fn ask_to_update(&self, version: &str) -> bool {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&NSString::from_str(&format!(
            "Update Gainlet to {version}?"
        )));
        alert.setInformativeText(ns_string!(
            "A newer release is on GitHub. Gainlet will quit, install it, and open again."
        ));
        alert.addButtonWithTitle(ns_string!("Update"));
        alert.addButtonWithTitle(ns_string!("Later"));
        raise_alert(&alert);
        alert.runModal() == 1000
    }

    fn tell(&self, title: &str, body: &str) {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(body));
        alert.addButtonWithTitle(ns_string!("OK"));
        raise_alert(&alert);
        alert.runModal();
    }

    fn sync_apps(&self, snapshot: &Snapshot, dragging: bool) {
        let keys: Vec<_> = snapshot.apps.iter().map(|app| app.key.clone()).collect();
        let same = self
            .ivars()
            .rows
            .borrow()
            .iter()
            .map(|row| row.key.clone())
            .eq(keys.iter().cloned());
        if !same {
            self.rebuild_apps(snapshot);
        }
        for (index, app) in snapshot.apps.iter().enumerate() {
            let rows = self.ivars().rows.borrow();
            let Some(row) = rows.get(index) else {
                continue;
            };
            row.star.setTitle(&NSString::from_str(if app.favorite {
                "★"
            } else {
                "☆"
            }));
            set_speaker_tint(&row.speaker, app.playing);
            set_slider(&row.slider, app.gain * 100.0, dragging);
            set_text(&row.percent, &format!("{:.0}%", app.gain * 100.0));
            if !dragging {
                row.inherit.setState(if app.eq_inherit { 1 } else { 0 });
                row.inherit.setTitle(&NSString::from_str(&inherit_title(
                    app.eq_inherit,
                    &snapshot.general_preset,
                    &app.eq_preset,
                )));
                row.eq_row.setHidden(app.eq_inherit);
                select_preset(&row.eq_preset, &app.eq_preset);
                for (band, slider) in row.eq_sliders.iter().enumerate() {
                    set_slider(slider, app.eq_bands[band], false);
                }
            }
            if !dragging {
                let output = redirect_index(&snapshot.output_devices, app.redirect.as_deref());
                if row.redirect.indexOfSelectedItem() != output {
                    row.redirect.selectItemAtIndex(output);
                }
                let input = redirect_index(&snapshot.input_devices, app.input_redirect.as_deref());
                if row.input_redirect.indexOfSelectedItem() != input {
                    row.input_redirect.selectItemAtIndex(input);
                }
            }
        }
    }

    fn rebuild_apps(&self, snapshot: &Snapshot) {
        let parts = self.parts();
        let existing = parts.apps.arrangedSubviews();
        for index in 0..existing.count() {
            let view = existing.objectAtIndex(index);
            parts.apps.removeArrangedSubview(&view);
            view.removeFromSuperview();
        }
        let mtm = self.mtm();
        let target: &AnyObject = self;
        let mut rows = Vec::new();
        for (index, app) in snapshot.apps.iter().enumerate() {
            let icon = app_icon(mtm, &app.key, app.bundle_path.as_deref());
            let star = push_button(
                mtm,
                if app.favorite { "★" } else { "☆" },
                TAG_APP_FAVORITE + index as isize,
                target,
            );
            star.setBordered(false);
            let speaker = speaker_mark(mtm, app.playing);
            let inherit = checkbox(
                mtm,
                &inherit_title(app.eq_inherit, &snapshot.general_preset, &app.eq_preset),
                TAG_APP_INHERIT + index as isize,
                target,
            );
            keep_compact(&inherit);
            let name = body_label(mtm, &app.name);
            pin_width(&name, 130.0);
            let slider = slider(mtm, 0.0, 150.0, TAG_APP_GAIN + index as isize, target);
            slider
                .widthAnchor()
                .constraintGreaterThanOrEqualToConstant(160.0)
                .setActive(true);
            let percent = percent_label(mtm);
            let redirect = device_popup(mtm, TAG_APP_REDIRECT + index as isize, target);
            let input_redirect = device_popup(mtm, TAG_APP_INPUT + index as isize, target);
            fill_redirect(&redirect, &snapshot.output_devices, app.redirect.as_deref());
            fill_redirect(
                &input_redirect,
                &snapshot.input_devices,
                app.input_redirect.as_deref(),
            );
            let devices = device_pair(mtm, redirect.clone(), input_redirect.clone());
            let line = row(
                mtm,
                vec![
                    view_box(star.clone()),
                    view_box(speaker.clone()),
                    view_box(icon),
                    view_box(name),
                    view_box(inherit.clone()),
                    view_box(slider.clone()),
                    view_box(percent.clone()),
                    devices,
                ],
            );
            let (eq_preset, eq_sliders, eq_row) = eq_strip(
                mtm,
                TAG_APP_EQ_PRESET + index as isize,
                TAG_APP_EQ_BAND + index as isize * 10,
                target,
            );
            eq_row.setHidden(app.eq_inherit);
            parts.apps.addArrangedSubview(&*line);
            parts.apps.addArrangedSubview(&*eq_row);
            rows.push(AppRowUi {
                key: app.key.clone(),
                star,
                speaker,
                slider,
                percent,
                redirect,
                input_redirect,
                inherit,
                eq_preset,
                eq_sliders,
                eq_row,
                row: line,
            });
        }
        if snapshot.apps.is_empty() {
            let empty = secondary_label(mtm, "Apps show up here after they play audio.");
            parts.apps.addArrangedSubview(&*empty);
        }
        let manage = push_button(mtm, "Manage Apps…", TAG_MANAGE_APPS, target);
        parts.apps.addArrangedSubview(&manage);
        *self.ivars().rows.borrow_mut() = rows;
    }

    fn manage_apps(&self) {
        let quiet: Vec<(String, String)> = {
            let engine = self.ivars().engine.borrow();
            engine
                .snapshot()
                .apps
                .iter()
                .filter(|app| !app.playing)
                .map(|app| (app.key.clone(), app.name.clone()))
                .collect()
        };
        if quiet.is_empty() {
            self.tell(
                "Nothing to remove",
                "Every app in the list is playing right now.",
            );
            return;
        }
        let mtm = self.mtm();
        let stack =
            NSStackView::stackViewWithViews(&objc2_foundation::NSArray::from_slice(&[]), mtm);
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        stack.setAlignment(NSLayoutAttribute::Leading);
        stack.setSpacing(4.0);
        let mut boxes = Vec::new();
        for (_key, name) in &quiet {
            let button = checkbox(mtm, name, 0, self);
            stack.addArrangedSubview(&button);
            boxes.push(button);
        }
        let height = (quiet.len() as f64 * 26.0).clamp(26.0, 280.0);
        let scroll: Retained<NSScrollView> = unsafe {
            msg_send![NSScrollView::alloc(mtm), initWithFrame: NSRect::new(NSPoint::ZERO, NSSize::new(360.0, height))]
        };
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        unsafe {
            let _: () = msg_send![&*stack, setTranslatesAutoresizingMaskIntoConstraints: false];
        }
        scroll.setDocumentView(Some(&stack));
        let clip = scroll.contentView();
        stack
            .topAnchor()
            .constraintEqualToAnchor(&clip.topAnchor())
            .setActive(true);
        stack
            .leadingAnchor()
            .constraintEqualToAnchor(&clip.leadingAnchor())
            .setActive(true);
        stack
            .trailingAnchor()
            .constraintEqualToAnchor(&clip.trailingAnchor())
            .setActive(true);
        let alert = NSAlert::new(mtm);
        alert.setMessageText(ns_string!("Manage Apps"));
        alert.setInformativeText(ns_string!(
            "Remove apps that are not playing. They come back if they play again."
        ));
        alert.setAccessoryView(Some(&scroll));
        alert.addButtonWithTitle(ns_string!("Remove"));
        alert.addButtonWithTitle(ns_string!("Cancel"));
        raise_alert(&alert);
        if alert.runModal() != 1000 {
            return;
        }
        let selected: Vec<String> = quiet
            .into_iter()
            .zip(boxes)
            .filter(|(_, button)| button.state() == 1)
            .map(|((key, _), _)| key)
            .collect();
        if selected.is_empty() {
            return;
        }
        let mut engine = self.ivars().engine.borrow_mut();
        for key in selected {
            engine.forget_app(&key);
        }
    }
}

pub struct Session {
    _controller: Retained<Controller>,
}

pub fn start(mtm: MainThreadMarker, menu: MenuBar) -> Session {
    Session {
        _controller: Controller::new(mtm, menu),
    }
}

fn eq_strip(
    mtm: MainThreadMarker,
    preset_tag: isize,
    band_tag: isize,
    target: &AnyObject,
) -> (
    Retained<NSPopUpButton>,
    Vec<Retained<NSSlider>>,
    Retained<NSStackView>,
) {
    let preset =
        NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::ZERO, false);
    wire(&preset, preset_tag, target);
    pin_width(&preset, 140.0);
    fill_presets(&preset);
    let mut sliders = Vec::with_capacity(10);
    let mut columns = Vec::with_capacity(10);
    for band in 0..10 {
        let (slider, column) = eq_column(mtm, band_label(band), band_tag + band as isize, target);
        sliders.push(slider);
        columns.push(column);
    }
    let bands = row(mtm, columns);
    let preset_view = view_box(preset.clone());
    let bands_view = view_box(bands);
    let strip = NSStackView::stackViewWithViews(
        &objc2_foundation::NSArray::from_slice(&[&*preset_view, &*bands_view]),
        mtm,
    );
    strip.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    strip.setAlignment(NSLayoutAttribute::Leading);
    strip.setSpacing(6.0);
    (preset, sliders, strip)
}

fn eq_column(
    mtm: MainThreadMarker,
    title: &str,
    tag: isize,
    target: &AnyObject,
) -> (Retained<NSSlider>, Retained<NSView>) {
    let label = secondary_label(mtm, title);
    unsafe {
        let _: () = msg_send![&*label, setFont: &*NSFont::systemFontOfSize(10.0)];
        let _: () = msg_send![&*label, setAlignment: NSTextAlignment::Center];
    }
    let slider = slider(mtm, -12.0, 12.0, tag, target);
    slider.setVertical(true);
    pin_width(&slider, 28.0);
    slider
        .heightAnchor()
        .constraintEqualToConstant(72.0)
        .setActive(true);
    let label_view = view_box(label);
    let slider_view = view_box(slider.clone());
    let column = NSStackView::stackViewWithViews(
        &objc2_foundation::NSArray::from_slice(&[&*label_view, &*slider_view]),
        mtm,
    );
    column.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    column.setAlignment(NSLayoutAttribute::CenterX);
    column.setSpacing(2.0);
    (slider, as_view(column))
}

fn fill_presets(popup: &NSPopUpButton) {
    popup.removeAllItems();
    for preset in PRESETS {
        popup.addItemWithTitle(&NSString::from_str(preset.label));
    }
    popup.addItemWithTitle(ns_string!("Custom"));
}

fn select_preset(popup: &NSPopUpButton, preset: &str) {
    let index = EqCurve {
        preset: preset.to_string(),
        bands: [0.0; 10],
    }
    .preset_index();
    if popup.indexOfSelectedItem() != index {
        popup.selectItemAtIndex(index);
    }
}

fn inherit_title(inherit: bool, general_preset: &str, own_preset: &str) -> String {
    let name = preset_label(if inherit { general_preset } else { own_preset });
    if inherit {
        format!("Inherits {name}")
    } else {
        format!("Own {name}")
    }
}

fn app_still_installed(key: &str, bundle_path: Option<&str>) -> bool {
    if key.starts_with("proc:") {
        return true;
    }
    if let Some(path) = bundle_path {
        if std::path::Path::new(path).exists() {
            return true;
        }
    }
    if key.contains('.') {
        return NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(key))
            .is_some();
    }
    true
}

fn preset_id(index: isize) -> Option<&'static str> {
    PRESETS.get(index as usize).map(|preset| preset.id)
}

fn speaker_mark(mtm: MainThreadMarker, playing: bool) -> Retained<NSImageView> {
    let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::ZERO);
    view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        ns_string!("speaker.wave.2.fill"),
        Some(ns_string!("Playing")),
    );
    view.setImage(image.as_deref());
    pin_size(&view, 14.0);
    set_speaker_tint(&view, playing);
    view
}

fn set_speaker_tint(view: &NSImageView, playing: bool) {
    let playing_color = NSColor::controlAccentColor();
    let idle = NSColor::tertiaryLabelColor();
    view.setContentTintColor(Some(if playing { &playing_color } else { &idle }));
}

fn app_icon(mtm: MainThreadMarker, key: &str, bundle_path: Option<&str>) -> Retained<NSImageView> {
    let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::ZERO);
    view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    view.setImage(icon_for_app(key, bundle_path).as_deref());
    pin_size(&view, 18.0);
    view
}

fn icon_for_app(key: &str, bundle_path: Option<&str>) -> Option<Retained<NSImage>> {
    let workspace = NSWorkspace::sharedWorkspace();
    if let Some(path) = bundle_path.filter(|path| std::path::Path::new(path).exists()) {
        return Some(workspace.iconForFile(&NSString::from_str(path)));
    }
    if key.starts_with("proc:") {
        return None;
    }
    let url = workspace.URLForApplicationWithBundleIdentifier(&NSString::from_str(key))?;
    let path = url.path()?;
    Some(workspace.iconForFile(&path))
}

fn pin_size(view: &NSView, size: f64) {
    pin_width(view, size);
    view.heightAnchor()
        .constraintEqualToConstant(size)
        .setActive(true);
    view.setContentHuggingPriority_forOrientation(
        NSLayoutPriorityRequired,
        NSLayoutConstraintOrientation::Vertical,
    );
}

fn slider(
    mtm: MainThreadMarker,
    min: f64,
    max: f64,
    tag: isize,
    target: &AnyObject,
) -> Retained<NSSlider> {
    let slider: Retained<NSSlider> =
        unsafe { msg_send![NSSlider::alloc(mtm), initWithFrame: NSRect::ZERO] };
    slider.setMinValue(min);
    slider.setMaxValue(max);
    wire(&slider, tag, target);
    unsafe {
        let _: () = msg_send![&*slider, setContinuous: true];
    }
    slider.setContentHuggingPriority_forOrientation(
        NSLayoutPriorityDefaultLow,
        NSLayoutConstraintOrientation::Horizontal,
    );
    slider
}

fn popup(mtm: MainThreadMarker, tag: isize, target: &AnyObject) -> Retained<NSPopUpButton> {
    let popup =
        NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::ZERO, false);
    wire(&popup, tag, target);
    pin_width(&popup, 220.0);
    popup
}

fn checkbox(
    mtm: MainThreadMarker,
    title: &str,
    tag: isize,
    target: &AnyObject,
) -> Retained<NSButton> {
    let button = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(sel!(controlChanged:)),
            mtm,
        )
    };
    button.setTag(tag);
    button
}

fn push_button(
    mtm: MainThreadMarker,
    title: &str,
    tag: isize,
    target: &AnyObject,
) -> Retained<NSButton> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(sel!(controlChanged:)),
            mtm,
        )
    };
    button.setTag(tag);
    if liquid_glass_available() {
        button.setBezelStyle(NSBezelStyle::Glass);
    }
    button
}

fn wire(control: &NSControl, tag: isize, target: &AnyObject) {
    control.setTag(tag);
    unsafe {
        let _: () = msg_send![control, setTarget: target];
        let _: () = msg_send![control, setAction: sel!(controlChanged:)];
    }
}

fn heading(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    unsafe {
        let _: () = msg_send![&*label, setFont: &*NSFont::boldSystemFontOfSize(13.0)];
    }
    label.setTextColor(Some(&NSColor::labelColor()));
    label
}

fn body_label(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setTextColor(Some(&NSColor::labelColor()));
    label
}

fn secondary_label(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label
}

fn side_label(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = secondary_label(mtm, text);
    pin_width(&label, 28.0);
    label
}

fn fixed_label(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = secondary_label(mtm, text);
    pin_width(&label, 16.0);
    label
}

fn label_box(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = body_label(mtm, text);
    pin_width(&label, 72.0);
    label
}

fn balance_label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = secondary_label(mtm, "Centered");
    unsafe {
        let _: () = msg_send![&*label, setAlignment: NSTextAlignment::Right];
    }
    pin_width(&label, 72.0);
    label
}

fn percent_label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = secondary_label(mtm, "");
    unsafe {
        let _: () = msg_send![&*label, setAlignment: NSTextAlignment::Right];
    }
    pin_width(&label, 48.0);
    label
}

fn row(mtm: MainThreadMarker, views: Vec<Retained<NSView>>) -> Retained<NSStackView> {
    let refs: Vec<&NSView> = views.iter().map(|view| &**view).collect();
    let stack = NSStackView::stackViewWithViews(&objc2_foundation::NSArray::from_slice(&refs), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    stack.setAlignment(NSLayoutAttribute::CenterY);
    stack.setSpacing(8.0);
    stack.setDistribution(NSStackViewDistribution::Fill);
    stack
}

fn as_view<T: objc2::Message>(view: Retained<T>) -> Retained<NSView> {
    unsafe { Retained::cast_unchecked(view) }
}

fn view_box<T: objc2::Message>(view: Retained<T>) -> Retained<NSView> {
    as_view(view)
}

fn liquid_glass_available() -> bool {
    use_liquid_glass(
        NSProcessInfo::processInfo()
            .operatingSystemVersion()
            .majorVersion,
        AnyClass::get(c"NSGlassEffectView").is_some(),
    )
}

fn use_liquid_glass(major: isize, class_present: bool) -> bool {
    major >= 26 && class_present
}

fn mount_liquid_glass(
    mtm: MainThreadMarker,
    window: &NSWindow,
    content: &NSView,
) -> Retained<NSView> {
    window.setTitlebarAppearsTransparent(true);
    window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);

    let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), NSRect::ZERO);
    glass.setStyle(NSGlassEffectViewStyle::Regular);
    glass.setCornerRadius(16.0);
    let container: Retained<NSView> =
        unsafe { msg_send![NSView::alloc(mtm), initWithFrame: NSRect::ZERO] };
    unsafe {
        let _: () = msg_send![&*glass, setTranslatesAutoresizingMaskIntoConstraints: false];
        let _: () = msg_send![&*container, setTranslatesAutoresizingMaskIntoConstraints: false];
    }
    glass.setContentView(Some(&container));
    content.addSubview(&glass);
    pin_edges(&glass, content);
    pin_edges(&container, &glass);
    container
}

fn pin_edges(view: &NSView, parent: &NSView) {
    view.topAnchor()
        .constraintEqualToAnchor(&parent.topAnchor())
        .setActive(true);
    view.bottomAnchor()
        .constraintEqualToAnchor(&parent.bottomAnchor())
        .setActive(true);
    view.leadingAnchor()
        .constraintEqualToAnchor(&parent.leadingAnchor())
        .setActive(true);
    view.trailingAnchor()
        .constraintEqualToAnchor(&parent.trailingAnchor())
        .setActive(true);
}

fn keep_compact(view: &NSView) {
    view.setContentHuggingPriority_forOrientation(
        NSLayoutPriorityRequired,
        NSLayoutConstraintOrientation::Horizontal,
    );
    view.setContentCompressionResistancePriority_forOrientation(
        NSLayoutPriorityRequired,
        NSLayoutConstraintOrientation::Horizontal,
    );
}

fn stretch(label: Retained<NSTextField>) -> Retained<NSView> {
    label.setContentHuggingPriority_forOrientation(
        NSLayoutPriorityDefaultLow,
        NSLayoutConstraintOrientation::Horizontal,
    );
    view_box(label)
}

fn pin_width(view: &NSView, width: f64) {
    view.widthAnchor()
        .constraintEqualToConstant(width)
        .setActive(true);
    view.setContentHuggingPriority_forOrientation(
        NSLayoutPriorityRequired,
        NSLayoutConstraintOrientation::Horizontal,
    );
}

fn set_text(label: &NSTextField, text: &str) {
    label.setStringValue(&NSString::from_str(text));
}

fn set_slider(slider: &NSSlider, value: f32, dragging: bool) {
    if dragging {
        return;
    }
    slider.setDoubleValue(f64::from(value));
}

fn set_enabled(control: &NSControl, enabled: bool) {
    control.setEnabled(enabled);
}

fn fill_popup(button: &NSPopUpButton, devices: &[DeviceInfo], selected: u32, dragging: bool) {
    if dragging {
        return;
    }
    let titles: Vec<_> = devices.iter().map(|device| device.name.clone()).collect();
    let current = (0..button.numberOfItems())
        .map(|index| button.itemTitleAtIndex(index).to_string())
        .collect::<Vec<_>>();
    if current != titles {
        button.removeAllItems();
        for title in &titles {
            button.addItemWithTitle(&NSString::from_str(title));
        }
    }
    if let Some(index) = devices.iter().position(|device| device.id == selected) {
        if button.indexOfSelectedItem() != index as isize {
            button.selectItemAtIndex(index as isize);
        }
    }
}

fn device_popup(mtm: MainThreadMarker, tag: isize, target: &AnyObject) -> Retained<NSPopUpButton> {
    let popup =
        NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::ZERO, false);
    wire(&popup, tag, target);
    pin_width(&popup, 140.0);
    popup
}

fn device_pair(
    mtm: MainThreadMarker,
    output: Retained<NSPopUpButton>,
    input: Retained<NSPopUpButton>,
) -> Retained<NSView> {
    as_view(row(
        mtm,
        vec![
            as_view(side_label(mtm, "Out")),
            view_box(output),
            as_view(side_label(mtm, "In")),
            view_box(input),
        ],
    ))
}

fn fill_redirect(button: &NSPopUpButton, devices: &[DeviceInfo], selected: Option<&str>) {
    button.removeAllItems();
    button.addItemWithTitle(ns_string!("Inherit"));
    for device in devices {
        button.addItemWithTitle(&NSString::from_str(&device.name));
    }
    button.selectItemAtIndex(redirect_index(devices, selected));
}

fn redirect_index(devices: &[DeviceInfo], selected: Option<&str>) -> isize {
    match selected {
        Some(uid) => devices
            .iter()
            .position(|device| device.uid == uid)
            .map(|index| index as isize + 1)
            .unwrap_or(0),
        None => 0,
    }
}

fn is_popup_tag(tag: isize) -> bool {
    matches!(
        tag,
        TAG_OUTPUT_DEVICE | TAG_INPUT_DEVICE | TAG_ALERTS_DEVICE | TAG_EQ_PRESET
    ) || (TAG_APP_REDIRECT..TAG_APP_FAVORITE).contains(&tag)
        || (TAG_APP_EQ_PRESET..TAG_APP_EQ_BAND).contains(&tag)
        || (TAG_APP_INPUT..TAG_APP_INPUT + 1000).contains(&tag)
}

fn raise_alert(alert: &NSAlert) {
    let panel = alert.window();
    panel.setLevel(NSPopUpMenuWindowLevel);
    panel.orderFrontRegardless();
}

fn device_id(devices: &[DeviceInfo], index: isize) -> Option<u32> {
    devices.get(index as usize).map(|device| device.id)
}

#[cfg(test)]
mod tests {
    use super::use_liquid_glass;

    #[test]
    fn liquid_glass_starts_at_macos_26_when_the_class_exists() {
        assert!(!use_liquid_glass(15, true));
        assert!(!use_liquid_glass(26, false));
        assert!(use_liquid_glass(26, true));
        assert!(use_liquid_glass(27, true));
    }

    #[test]
    fn inherited_row_names_the_general_preset() {
        assert_eq!(super::inherit_title(true, "rock", "jazz"), "Inherits Rock");
        assert_eq!(super::inherit_title(false, "rock", "jazz"), "Own Jazz");
        assert_eq!(
            super::inherit_title(true, "custom", "normal"),
            "Inherits Custom"
        );
    }
}

fn balance_text(pan: f32) -> String {
    if (pan - 0.5).abs() < 0.02 {
        "Centered".to_string()
    } else if pan < 0.5 {
        format!("L {:.0}", (0.5 - pan) * 200.0)
    } else {
        format!("R {:.0}", (pan - 0.5) * 200.0)
    }
}

// Silence unused import if a row view is only held to keep the stack alive.
impl AppRowUi {
    fn _keep(&self) -> &NSView {
        &self.row
    }
}
