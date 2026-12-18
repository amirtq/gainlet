use std::collections::HashMap;

use eframe::egui::{
    self, CentralPanel, Color32, ComboBox, CornerRadius, Frame, Label, Margin, RichText,
    ScrollArea, Slider, Stroke, Vec2,
};

use crate::engine::Engine;
use crate::menu_bar::MenuBar;
use crate::model::{AppRow, DeviceInfo, Snapshot};
use crate::update::{UpdateState, Updater, VERSION};

const PANEL_WIDTH: f32 = 900.0;

const GREEN: Color32 = Color32::from_rgb(78, 186, 132);
const GREEN_DIM: Color32 = Color32::from_rgb(46, 92, 74);
const BG: Color32 = Color32::from_rgb(28, 30, 34);
const CARD: Color32 = Color32::from_rgb(36, 40, 44);
const SYSTEM: Color32 = Color32::from_rgb(32, 52, 46);
const TEXT: Color32 = Color32::from_rgb(232, 234, 236);
const DIM: Color32 = Color32::from_rgb(148, 154, 160);
const WARN: Color32 = Color32::from_rgb(232, 168, 96);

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
                RichText::new(format!(
                    "Gainlet {VERSION}. The menu-bar icon opens this panel. Closing it leaves Gainlet running. Quit exits."
                ))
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
                GREEN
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
    card(ui, SYSTEM, |ui| {
        ui.label(RichText::new("System").strong().size(16.0).color(TEXT));
        ui.add_space(6.0);
        volume_row(
            ui,
            "Output",
            "output",
            snapshot.output_volume,
            0.0..=1.0,
            knobs,
            now,
            |value| engine.set_output_volume(value),
        );
        ui.horizontal(|ui| {
            ui.add_space(116.0);
            let mute = snapshot.output_muted;
            if ui
                .selectable_label(mute, if mute { "Muted" } else { "Mute" })
                .clicked()
            {
                engine.set_output_muted(!mute);
            }
            device_picker(
                ui,
                "output-device",
                &snapshot.output_devices,
                snapshot.output_device,
                |id| {
                    engine.set_output_device(id);
                },
            );
        });

        if snapshot.balance_supported {
            ui.add_space(4.0);
            balance_row(ui, engine, snapshot, knobs, now);
        }

        ui.add_space(4.0);
        match snapshot.input_volume {
            Some(volume) => {
                volume_row(
                    ui,
                    "Input",
                    "input",
                    volume,
                    0.0..=1.0,
                    knobs,
                    now,
                    |value| engine.set_input_volume(value),
                );
            }
            None => {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [108.0, 22.0],
                        Label::new(RichText::new("Input").strong().color(TEXT)),
                    );
                    ui.label(RichText::new("No volume control").color(DIM));
                });
            }
        }
        ui.horizontal(|ui| {
            ui.add_space(116.0);
            device_picker(
                ui,
                "input-device",
                &snapshot.input_devices,
                snapshot.input_device,
                |id| {
                    engine.set_input_device(id);
                },
            );
        });

        ui.add_space(4.0);
        volume_row(
            ui,
            "Sound Effects",
            "effects",
            snapshot.effects_volume,
            0.0..=1.0,
            knobs,
            now,
            |value| engine.set_effects_volume(value),
        );
        ui.horizontal(|ui| {
            ui.add_space(116.0);
            device_picker(
                ui,
                "effects-device",
                &snapshot.effects_devices,
                snapshot.effects_device,
                |id| engine.set_effects_device(id),
            );
        });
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
        let response = ui.add(
            Slider::new(&mut pan, 0.0..=1.0)
                .show_value(false)
                .trailing_fill(true),
        );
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
        ui.label(
            RichText::new("Applications")
                .strong()
                .size(16.0)
                .color(TEXT),
        );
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
                    GREEN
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
                .color(if row.playing { GREEN } else { DIM })
                .size(10.0),
        );
        ui.add_sized(
            [120.0, 22.0],
            Label::new(RichText::new(&row.name).color(color)).truncate(),
        );

        let id = format!("gain:{}", row.key);
        let mut gain = knob(knobs, &id, row.gain, now);
        let response = ui.add(
            Slider::new(&mut gain, 0.0..=1.5)
                .show_value(false)
                .trailing_fill(true),
        );
        if response.changed() {
            knobs.insert(id, (gain, now + 0.45));
            engine.set_app_gain(&row.key, gain);
        }
        ui.add_sized(
            [48.0, 22.0],
            Label::new(
                RichText::new(format!("{:.0}%", gain * 100.0))
                    .color(if row.captured { GREEN } else { DIM })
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

fn volume_row(
    ui: &mut egui::Ui,
    title: &str,
    id: &str,
    current: f32,
    range: std::ops::RangeInclusive<f32>,
    knobs: &mut HashMap<String, (f32, f64)>,
    now: f64,
    mut apply: impl FnMut(f32),
) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [108.0, 22.0],
            Label::new(RichText::new(title).strong().color(TEXT)),
        );
        let mut value = knob(knobs, id, current, now);
        let response = ui.add(
            Slider::new(&mut value, range)
                .show_value(false)
                .trailing_fill(true),
        );
        if response.changed() {
            knobs.insert(id.to_string(), (value, now + 0.45));
            apply(value);
        }
        ui.add_sized(
            [48.0, 22.0],
            Label::new(
                RichText::new(format!("{:.0}%", value * 100.0))
                    .color(DIM)
                    .monospace(),
            ),
        );
    });
}

fn device_picker(
    ui: &mut egui::Ui,
    id: &str,
    devices: &[DeviceInfo],
    selected_id: u32,
    mut apply: impl FnMut(u32),
) {
    let label = devices
        .iter()
        .find(|device| device.id == selected_id)
        .map(|device| device.name.as_str())
        .unwrap_or("No device");
    let mut chosen = selected_id;
    ComboBox::from_id_salt(id)
        .selected_text(label)
        .width(220.0)
        .show_ui(ui, |ui| {
            for device in devices {
                ui.selectable_value(&mut chosen, device.id, &device.name);
            }
        });
    if chosen != selected_id {
        apply(chosen);
    }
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
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, add);
}

fn style(ctx: &egui::Context) {
    ctx.global_style_mut(|style| {
        style.visuals.window_fill = BG;
        style.visuals.panel_fill = BG;
        style.visuals.extreme_bg_color = Color32::from_rgb(22, 24, 28);
        style.visuals.faint_bg_color = Color32::from_rgb(44, 48, 54);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(48, 54, 58);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(58, 66, 70);
        style.visuals.widgets.active.bg_fill = GREEN_DIM;
        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        style.visuals.selection.bg_fill = GREEN;
        style.visuals.selection.stroke = Stroke::new(1.0, GREEN);
        style.visuals.slider_trailing_fill = true;
        style.visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
        style.visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
        style.visuals.widgets.active.corner_radius = CornerRadius::same(6);
        style.spacing.slider_width = 190.0;
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    });
}
