//! Code, camera preview, device selection and mute switches.
use eframe::egui::{self, Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2};

use crate::app::{App, Screen};
use crate::fonts::{font_bold, font_medium};
use crate::icons::Icon;
use crate::theme::{Tokens, ds};
use crate::widgets::{
    Tone, ToolStyle, banner, card, icon_button, paint_cover, paint_initials, primary_button,
    secondary_button, tool_button, tool_size,
};

/// Room kept under the device settings for "Tham gia", "Quay lại" and the test-mode note.
const ACTIONS_HEIGHT: f32 = 160.0;
const PANEL: f32 = 340.0;
/// Width the side panel may shrink to in a small window.
const PANEL_MIN: f32 = 240.0;

impl App {
    pub(crate) fn prejoin_screen(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        egui::Panel::top("prejoin_header")
            .exact_size(ds::TOPBAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(t.card)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    self.brand(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.theme_toggle(ui);
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.bg).inner_margin(ds::GAP))
            .show(ui, |ui| {
                if self.calls.current.is_some() {
                    self.connecting_call(ui);
                    return;
                }
                let area = ui.available_rect_before_wrap();
                let tool = tool_size(false);
                let card_edges = 2.0 * ds::PAD_COMPACT + 2.0;
                let width = ((area.width() - ds::GAP) / 2.0 - card_edges).clamp(PANEL_MIN, PANEL);
                let side = width + card_edges;
                let preview_width = (area.width() - side - ds::GAP)
                    .min((area.height() - tool.y - ds::GAP) * 16.0 / 9.0)
                    .clamp(240.0, 720.0);
                let preview_height = preview_width * 9.0 / 16.0;
                let total = preview_width + ds::GAP + side;
                let left = area.left() + ((area.width() - total) / 2.0).max(0.0);
                let top = area.top()
                    + ((area.height() - preview_height - tool.y - ds::GAP) / 3.0).max(0.0);

                let preview =
                    Rect::from_min_size(pos2(left, top), vec2(preview_width, preview_height));
                self.preview_tile(ui, preview);
                let switches = Rect::from_center_size(
                    pos2(
                        preview.center().x,
                        preview.bottom() + ds::GAP + tool.y / 2.0,
                    ),
                    vec2(2.0 * tool.x + 8.0, tool.y),
                );
                ui.scope_builder(UiBuilder::new().max_rect(switches), |ui| {
                    ui.horizontal(|ui| self.device_switches(ui));
                });

                // The panel uses the whole height: the device settings scroll when they do not
                // fit, and "Tham gia" stays in view at the bottom.
                let panel = Rect::from_min_max(
                    pos2(preview.right() + ds::GAP, area.top()),
                    pos2(preview.right() + ds::GAP + side, area.bottom()),
                );
                ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
                    card()(&t).show(ui, |ui| {
                        ui.set_width(width);
                        let settings_height =
                            (panel.height() - 2.0 * ds::PAD_COMPACT - 2.0 - ACTIONS_HEIGHT)
                                .max(120.0);
                        self.prejoin_panel(ui, settings_height);
                    });
                });
            });
    }

    /// A call skips the device check: show that it connects, or why it did not.
    fn connecting_call(&mut self, ui: &mut Ui) {
        let title = self.call_title();
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            ui.label(
                RichText::new(title)
                    .font(font_bold(ds::TEXT_H2))
                    .color(Tokens::of(ui).heading),
            );
            if let Some(error) = self.join_error {
                banner(ui, Tone::Error, error);
                if primary_button(ui, "Thử lại", 220.0).clicked() {
                    self.retry_call();
                }
            } else {
                ui.spinner();
                ui.label("Đang kết nối cuộc gọi…");
            }
            if secondary_button(ui, "Kết thúc cuộc gọi", 220.0).clicked() {
                self.leave();
            }
        });
    }

    fn preview_tile(&mut self, ui: &mut Ui, rect: Rect) {
        let t = Tokens::of(ui);
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().rect_filled(rect, ds::RADIUS, t.muted_bg);
        let texture = self
            .preview
            .as_ref()
            .and_then(|p| self.textures.update(ui.ctx(), "preview", &p.slot));
        match texture {
            Some(texture) => paint_cover(ui, rect, &texture),
            None => {
                paint_initials(ui, rect, &self.settings.name);
                let failed = self.preview_failed();
                let text = if self.loading_devices {
                    "Đang tìm thiết bị…"
                } else if !self.has_camera() {
                    "Không tìm thấy camera"
                } else if failed {
                    "Không mở được camera"
                } else if self.settings.camera_off {
                    "Camera đang tắt"
                } else {
                    "Đang mở camera…"
                };
                ui.painter().text(
                    pos2(rect.center().x, rect.bottom() - 24.0),
                    egui::Align2::CENTER_CENTER,
                    text,
                    font_medium(ds::TEXT_SMALL),
                    t.muted_fg,
                );
            }
        }
    }

    fn device_switches(&mut self, ui: &mut Ui) {
        let mic = self.has_microphone() && !self.settings.mic_off;
        ui.add_enabled_ui(self.has_microphone(), |ui| {
            let (icon, hint, style) = if mic {
                (Icon::Mic, "Tắt mic", ToolStyle::Normal)
            } else {
                (Icon::MicOff, "Bật mic", ToolStyle::Off)
            };
            if tool_button(ui, icon, "Mic", hint, style, false).clicked() {
                self.settings.mic_off = mic;
            }
        });
        let cam = self.camera_usable() && !self.settings.camera_off;
        ui.add_enabled_ui(self.camera_usable(), |ui| {
            let (icon, hint, style) = if cam {
                (Icon::Camera, "Tắt camera", ToolStyle::Normal)
            } else {
                (Icon::CameraOff, "Bật camera", ToolStyle::Off)
            };
            if tool_button(ui, icon, "Camera", hint, style, false).clicked() {
                self.settings.camera_off = cam;
                self.update_preview();
            }
        });
    }

    fn prejoin_panel(&mut self, ui: &mut Ui, settings_height: f32) {
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .id_salt("prejoin_settings")
            .max_height(settings_height)
            .auto_shrink([false, true])
            .show(ui, |ui| self.prejoin_settings(ui, width));
        self.prejoin_actions(ui, width);
    }

    fn prejoin_settings(&mut self, ui: &mut Ui, width: f32) {
        let t = Tokens::of(ui);
        ui.label(
            RichText::new("Sẵn sàng tham gia")
                .font(font_bold(ds::TEXT_H2))
                .color(t.heading),
        );
        ui.horizontal(|ui| {
            ui.label("Mã phòng");
            ui.label(
                RichText::new(&self.code)
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            let (label, text) = match &self.meeting {
                Some(m) => ("Sao chép liên kết", m.join_url.clone()),
                None => ("Sao chép mã phòng", self.code.clone()),
            };
            if icon_button(ui, Icon::Copy, label).clicked() {
                ui.ctx().copy_text(text);
            }
        });

        ui.add_enabled_ui(!self.joining, |ui| {
            let synthetic = self.config.synthetic || self.config.fake;
            let names: Vec<String> = self
                .devices
                .microphones
                .iter()
                .map(|d| d.0.clone())
                .collect();
            if let Some(index) = device_picker(
                ui,
                "Mic",
                &names,
                self.microphone,
                synthetic.then_some("Âm thử (giả lập)"),
                "Không tìm thấy mic",
            ) {
                self.choose_microphone(index);
            }
            let names: Vec<String> = self.devices.cameras.iter().map(|d| d.0.clone()).collect();
            if let Some(index) = device_picker(
                ui,
                "Camera",
                &names,
                self.camera,
                synthetic.then_some("Hình thử (giả lập)"),
                "Không tìm thấy camera",
            ) {
                self.choose_camera(index);
            }
        });

        ui.add_enabled_ui(!self.joining, |ui| self.prejoin_audio_check(ui));

        let preview_failed = self.preview.as_ref().and_then(|p| p.error()).is_some();
        if !self.loading_devices && (preview_failed || !self.has_camera() || !self.has_microphone())
        {
            banner(
                ui,
                Tone::Warn,
                "Bạn vẫn có thể tham gia. Cắm thiết bị hoặc cấp quyền rồi thử lại.",
            );
            ui.add_enabled_ui(!self.joining, |ui| {
                if secondary_button(ui, "Thử lại thiết bị", width).clicked() {
                    self.load_devices();
                }
            });
        }
        self.recording_banner(ui);
        if let Some(error) = self.join_error {
            banner(ui, Tone::Error, error);
        }
    }

    /// "Tham gia" and "Quay lại", always visible under the settings.
    fn prejoin_actions(&mut self, ui: &mut Ui, width: f32) {
        ui.add_space(4.0);
        if self.joining {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Đang kết nối…");
            });
        } else {
            let label = if self.join_error.is_some() {
                "Thử lại"
            } else {
                "Tham gia"
            };
            ui.add_enabled_ui(!self.loading_devices, |ui| {
                if primary_button(ui, label, width).clicked() {
                    self.join();
                }
            });
        }
        if secondary_button(ui, "Quay lại", width).clicked() {
            self.leave();
        }
        if self.config.synthetic && self.screen == Screen::PreJoin {
            banner(ui, Tone::Warn, "Chế độ thử: không mở camera hay mic thật.");
        }
    }
}

/// Labelled drop-down; long device names are cut with "…".
pub(crate) fn device_picker(
    ui: &mut Ui,
    label: &str,
    names: &[String],
    selected: usize,
    synthetic: Option<&str>,
    missing: &str,
) -> Option<usize> {
    let t = Tokens::of(ui);
    let title = ui.label(
        RichText::new(label)
            .font(font_medium(ds::TEXT_SMALL))
            .color(t.heading),
    );
    let current = synthetic
        .or_else(|| names.get(selected).map(String::as_str))
        .unwrap_or(missing);
    let mut chosen = None;
    ui.add_enabled_ui(synthetic.is_none() && !names.is_empty(), |ui| {
        ui.spacing_mut().interact_size.y = ds::TAP_TARGET;
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width())
            .truncate()
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (index, name) in names.iter().enumerate() {
                    if ui.selectable_label(index == selected, name).clicked() {
                        chosen = Some(index);
                    }
                }
            })
            .response
            .labelled_by(title.id);
    });
    chosen
}
