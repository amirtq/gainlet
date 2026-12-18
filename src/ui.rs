use std::collections::HashMap;

use eframe::egui::{
    self, CentralPanel, Color32, ComboBox, CornerRadius, Frame, Label, Margin, RichText,
    ScrollArea, Slider, Stroke, Vec2,
};

use crate::engine::Engine;
use crate::menu_bar::MenuBar;
use crate::model::{AppRow, DeviceInfo, Snapshot};
use crate::update::{UpdateState, Updater, VERSION};

const PANEL_WIDTH: f32 = 860.0;

const ACCENT: Color32 = Color32::from_rgb(132, 156, 232);
const ACCENT_DEEP: Color32 = Color32::from_rgb(46, 58, 96);
const BG: Color32 = Color32::from_rgb(22, 23, 26);
const CARD: Color32 = Color32::from_rgb(30, 32, 36);
const BAND: Color32 = Color32::from_rgb(34, 40, 58);
const TEXT: Color32 = Color32::from_rgb(236, 237, 240);
const DIM: Color32 = Color32::from_rgb(154, 160, 170);
const WARN: Color32 = Color32::from_rgb(224, 164, 96);
const LINE: Color32 = Color32::from_rgb(52, 56, 64);

pub struct GainletApp {
    engine: Engine,
    knobs: HashMap<String, (f32, f64)>,
    menu: Option<MenuBar>,
    updater: Updater,
    panel_open: bool,
    quit: bool,
    placed: bool,
}

impl GainletApp {
    pub fn new(ctx: &egui::Context) -> Self {
        style(ctx);
        Self {
            engine: Engine::new(),
            knobs: HashMap::new(),
            menu: MenuBar::install(),
            updater: Updater::new(),
            panel_open: true,
            quit: false,
            placed: false,
        }
    }

    fn show_panel(&mut self, ctx: &egui::Context) {
        self.panel_open = true;
        if let Some(menu) = &self.menu {
            if let Some((x, y)) = menu.panel_origin(PANEL_WIDTH) {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
            }
            menu.activate();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn hide_panel(&mut self, ctx: &egui::Context) {
        self.panel_open = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
}

impl eframe::App for GainletApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.engine.refresh_if_due();
        self.updater.poll();
        if self.updater.ready() {
            match self.updater.begin_install() {
                Ok(()) => {
                    self.quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(message) => self.updater.fail(message),
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));

        if !self.placed {
            self.placed = true;
            self.show_panel(ctx);
        }

        if self.menu.as_ref().is_some_and(|menu| menu.take_click()) {
            if self.panel_open {
                self.hide_panel(ctx);
            } else {
                self.show_panel(ctx);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|input| input.viewport().close_requested()) && !self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_panel(&ctx);
        }

        let now = ui.input(|input| input.time);
        let snapshot = self.engine.snapshot().clone();

        CentralPanel::default().show(ui, |ui| {
            match header(ui, &snapshot, self.updater.state()) {
                HeaderAction::Update => self.updater.start_download(),
                HeaderAction::Quit => {
                    self.quit = true;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                HeaderAction::None => {}
            }
            ui.add_space(8.0);
            system_card(ui, &mut self.engine, &snapshot, &mut self.knobs, now);
            ui.add_space(10.0);
            apps_card(ui, &mut self.engine, &snapshot, &mut self.knobs, now);
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("Gainlet {VERSION}"))
                    .size(11.0)
                    .color(DIM),
            );
        });
    }
}

enum HeaderAction {
    None,
    Quit,
    Update,
}

fn header(ui: &mut egui::Ui, snapshot: &Snapshot, update: &UpdateState) -> HeaderAction {
    let mut action = HeaderAction::None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Gainlet").strong().size(20.0).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Quit").clicked() {
                action = HeaderAction::Quit;
            }
            match update {
                UpdateState::Available(release) => {
                    if ui
                        .small_button(format!("Update {}", release.version))
                        .clicked()
                    {
                        action = HeaderAction::Update;
                    }
                }
                UpdateState::Downloading(_) => {
                    ui.label(RichText::new("Downloading…").color(DIM).size(12.0));
                }
                UpdateState::Failed { message, .. } => {
                    ui.label(RichText::new(message).color(WARN).size(12.0));
                    if ui.small_button("Retry update").clicked() {
                        action = HeaderAction::Update;
                    }
                }
                UpdateState::Idle => {}
            }
            let color = if snapshot.status.starts_with("Ready")
                || snapshot.status.starts_with("Capturing")
            {
                ACCENT
            } else {
                WARN
            };
            ui.label(RichText::new(&snapshot.status).color(color).size(12.0));
        });
    });
    action
}

fn system_card(
    ui: &mut egui::Ui,
    engine: &mut Engine,
    snapshot: &Snapshot,
    knobs: &mut HashMap<String, (f32, f64)>,
    now: f64,
) {
    card(ui, CARD, |ui| {
        section_title(ui, "System");
        ui.add_space(6.0);
        card(ui, BAND, |ui| {
            let mute = snapshot.output_muted;
            let (volume, (toggled, device)) = level_row(
                ui,
                "Output",
                "output",
                snapshot.output_volume,
                0.0..=1.0,
                knobs,
                now,
                |ui| {
                    let toggled = ui
                        .selectable_label(mute, if mute { "Muted" } else { "Mute" })
                        .clicked();
                    let device = device_picker(
                        ui,
                        "output-device",
                        &snapshot.output_devices,
                        snapshot.output_device,
                    );
                    (toggled, device)
                },
            );
            if let Some(value) = volume {
                engine.set_output_volume(value);
            }
            if toggled {
                engine.set_output_muted(!mute);
            }
            if let Some(id) = device {
                engine.set_output_device(id);
            }
            if snapshot.balance_supported {
                ui.add_space(6.0);
                balance_row(ui, engine, snapshot, knobs, now);
            }
        });
        ui.add_space(8.0);
        match snapshot.input_volume {
            Some(volume) => {
                let (level, device) =
                    level_row(ui, "Input", "input", volume, 0.0..=1.0, knobs, now, |ui| {
                        device_picker(
                            ui,
                            "input-device",
                            &snapshot.input_devices,
                            snapshot.input_device,
                        )
                    });
                if let Some(value) = level {
                    engine.set_input_volume(value);
                }
                if let Some(id) = device {
                    engine.set_input_device(id);
                }
            }
            None => {
                let device = ui
                    .horizontal(|ui| {
                        row_label(ui, "Input");
                        ui.label(RichText::new("No level control").color(DIM));
                        device_picker(
                            ui,
                            "input-device",
                            &snapshot.input_devices,
                            snapshot.input_device,
                        )
                    })
                    .inner;
                if let Some(id) = device {
                    engine.set_input_device(id);
                }
            }
        }
        ui.add_space(4.0);
        let (level, device) = level_row(
            ui,
            "Alerts",
            "effects",
            snapshot.effects_volume,
            0.0..=1.0,
            knobs,
            now,
            |ui| {
                device_picker(
                    ui,
                    "effects-device",
                    &snapshot.effects_devices,
                    snapshot.effects_device,
                )
            },
        );
        if let Some(value) = level {
            engine.set_effects_volume(value);
        }
        if let Some(id) = device {
            engine.set_effects_device(id);
        }
    });
}

fn balance_row(
    ui: &mut egui::Ui,
    engine: &mut Engine,
    snapshot: &Snapshot,
    knobs: &mut HashMap<String, (f32, f64)>,
    now: f64,
) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [108.0, 22.0],
            Label::new(RichText::new("Balance").strong().color(TEXT)),
        );
        ui.label(RichText::new("L").color(DIM));
        let mut pan = knob(knobs, "balance", snapshot.balance, now);
        let response = ui.add(level_slider(&mut pan, 0.0..=1.0));
        if response.changed() {
            knobs.insert("balance".to_string(), (pan, now + 0.45));
            engine.set_balance(pan);
        }
        ui.label(RichText::new("R").color(DIM));
        ui.label(RichText::new(balance_text(pan)).color(DIM).size(12.0));
    });
}

fn apps_card(
    ui: &mut egui::Ui,
    engine: &mut Engine,
    snapshot: &Snapshot,
    knobs: &mut HashMap<String, (f32, f64)>,
    now: f64,
) {
    card(ui, CARD, |ui| {
        section_title(ui, "Applications");
        ui.add_space(4.0);
        if snapshot.apps.is_empty() {
            ui.label(
                RichText::new("Apps appear here after they have played audio once.").color(DIM),
            );
            return;
        }
        let height = (ui.available_height() - 36.0).max(140.0);
        ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for row in &snapshot.apps {
                    app_row(ui, engine, row, &snapshot.output_devices, knobs, now);
                    ui.add_space(2.0);
                }
            });
    });
}

fn app_row(
    ui: &mut egui::Ui,
    engine: &mut Engine,
    row: &AppRow,
    devices: &[DeviceInfo],
    knobs: &mut HashMap<String, (f32, f64)>,
    now: f64,
) {
    let color = if row.playing { TEXT } else { DIM };
    ui.horizontal(|ui| {
        let star = if row.favorite { "★" } else { "☆" };
        if ui
            .add(
                egui::Button::new(RichText::new(star).color(if row.favorite {
                    ACCENT
                } else {
                    DIM
                }))
                .frame(false),
            )
            .clicked()
        {
            engine.set_favorite(&row.key, !row.favorite);
        }
        ui.label(
            RichText::new(if row.playing { "●" } else { "○" })
                .color(if row.playing { ACCENT } else { DIM })
                .size(10.0),
        );
        ui.add_sized(
            [120.0, 22.0],
            Label::new(RichText::new(&row.name).color(color)).truncate(),
        );

        let id = format!("gain:{}", row.key);
        let mut gain = knob(knobs, &id, row.gain, now);
        let response = ui.add(level_slider(&mut gain, 0.0..=1.5));
        if response.changed() {
            knobs.insert(id, (gain, now + 0.45));
            engine.set_app_gain(&row.key, gain);
        }
        ui.add_sized(
            [48.0, 22.0],
            Label::new(
                RichText::new(format!("{:.0}%", gain * 100.0))
                    .color(if row.captured { ACCENT } else { DIM })
                    .monospace(),
            ),
        );

        let mut selected = row.redirect.clone().unwrap_or_default();
        let label = devices
            .iter()
            .find(|device| device.uid == selected)
            .map(|device| device.name.as_str())
            .unwrap_or(if selected.is_empty() {
                "No Redirect"
            } else {
                "Missing device"
            });
        ComboBox::from_id_salt(format!("redirect:{}", row.key))
            .selected_text(label)
            .width(180.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, String::new(), "No Redirect");
                for device in devices {
                    ui.selectable_value(&mut selected, device.uid.clone(), &device.name);
                }
            });
        let current = row.redirect.clone().unwrap_or_default();
        if selected != current {
            let redirect = if selected.is_empty() {
                None
            } else {
                Some(selected)
            };
            engine.set_app_redirect(&row.key, redirect);
        }
    });
}

fn level_row<R>(
    ui: &mut egui::Ui,
    title: &str,
    id: &str,
    current: f32,
    range: std::ops::RangeInclusive<f32>,
    knobs: &mut HashMap<String, (f32, f64)>,
    now: f64,
    trailing: impl FnOnce(&mut egui::Ui) -> R,
) -> (Option<f32>, R) {
    let mut changed = None;
    let side = ui
        .horizontal(|ui| {
            row_label(ui, title);
            let mut value = knob(knobs, id, current, now);
            let response = ui.add(level_slider(&mut value, range));
            if response.changed() {
                knobs.insert(id.to_string(), (value, now + 0.45));
                changed = Some(value);
            }
            ui.add_sized(
                [46.0, 22.0],
                Label::new(
                    RichText::new(format!("{:.0}%", value * 100.0))
                        .color(DIM)
                        .monospace(),
                ),
            );
            trailing(ui)
        })
        .inner;
    (changed, side)
}

fn level_slider<'a>(value: &'a mut f32, range: std::ops::RangeInclusive<f32>) -> Slider<'a> {
    Slider::new(value, range)
        .show_value(false)
        .trailing_fill(true)
        .handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.7 })
}

fn row_label(ui: &mut egui::Ui, title: &str) {
    ui.add_sized(
        [92.0, 22.0],
        Label::new(RichText::new(title).strong().color(TEXT)),
    );
}

fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).strong().size(15.0).color(TEXT));
}

fn device_picker(
    ui: &mut egui::Ui,
    id: &str,
    devices: &[DeviceInfo],
    selected_id: u32,
) -> Option<u32> {
    let label = devices
        .iter()
        .find(|device| device.id == selected_id)
        .map(|device| device.name.as_str())
        .unwrap_or("No device");
    let mut chosen = selected_id;
    ComboBox::from_id_salt(id)
        .selected_text(label)
        .width(200.0)
        .show_ui(ui, |ui| {
            for device in devices {
                ui.selectable_value(&mut chosen, device.id, &device.name);
            }
        });
    (chosen != selected_id).then_some(chosen)
}

fn knob(knobs: &HashMap<String, (f32, f64)>, id: &str, current: f32, now: f64) -> f32 {
    match knobs.get(id) {
        Some((value, until)) if now <= *until => *value,
        _ => current,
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

fn card(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .show(ui, add);
}

fn style(ctx: &egui::Context) {
    ctx.global_style_mut(|style| {
        style.visuals.window_fill = BG;
        style.visuals.panel_fill = BG;
        style.visuals.extreme_bg_color = Color32::from_rgb(18, 19, 22);
        style.visuals.faint_bg_color = Color32::from_rgb(40, 43, 50);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(44, 47, 54);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(54, 58, 68);
        style.visuals.widgets.active.bg_fill = ACCENT_DEEP;
        style.visuals.widgets.inactive.fg_stroke =
            Stroke::new(1.0, Color32::from_rgb(220, 224, 232));
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        style.visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
        style.visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
        style.visuals.widgets.active.corner_radius = CornerRadius::same(8);
        style.visuals.selection.bg_fill = ACCENT;
        style.visuals.selection.stroke = Stroke::new(1.0, ACCENT);
        style.visuals.slider_trailing_fill = true;
        style.visuals.window_corner_radius = CornerRadius::same(12);
        style.spacing.slider_width = 210.0;
        style.spacing.slider_rail_height = 6.0;
        style.spacing.item_spacing = Vec2::new(8.0, 7.0);
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
    });
}
