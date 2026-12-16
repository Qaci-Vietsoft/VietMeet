//! "Tên hiển thị", "Tạo phòng" and "Vào phòng bằng mã".
use eframe::egui::{self, Align, Key, Layout, RichText, Sense, Ui, vec2};

use crate::app::App;
use crate::fonts::{font_bold, font_regular};
use crate::icons;
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, banner, card, primary_button, secondary_button, text_field};

const WIDTH: f32 = 400.0;

impl App {
    /// PoC "Họp" start view embedded inside the Teams shell's Lịch tab (M1).
    pub(crate) fn calendar_poc_pane(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(ds::GAP);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                icons::paint_logo(ui.painter(), rect);
                ui.label(
                    RichText::new("Họp trực tuyến")
                        .font(font_bold(ds::TEXT_H1))
                        .color(t.heading),
                );
                ui.label(
                    RichText::new("Tạo phòng họp mới hoặc vào phòng bằng mã")
                        .font(font_regular(ds::TEXT_LABEL))
                        .color(t.muted_fg),
                );
                ui.add_space(ds::GAP);
                let side = ((ui.available_width() - WIDTH - 2.0 * ds::PAD_COMPACT) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    card()(&t).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(WIDTH);
                            self.start_form(ui);
                        });
                    });
                });
            });
            ui.add_space(ds::GAP);
        });
    }

    pub(crate) fn start_screen(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.bg).inner_margin(ds::GAP))
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    self.theme_toggle(ui);
                });
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                        icons::paint_logo(ui.painter(), rect);
                        ui.label(
                            RichText::new("VietMeet")
                                .font(font_bold(ds::TEXT_H1))
                                .color(t.heading),
                        );
                        ui.label(
                            RichText::new("Họp trực tuyến cho đội của bạn")
                                .font(font_regular(ds::TEXT_LABEL))
                                .color(t.muted_fg),
                        );
                        ui.add_space(ds::GAP);
                        let side =
                            ((ui.available_width() - WIDTH - 2.0 * ds::PAD_COMPACT) / 2.0).max(0.0);
                        ui.horizontal(|ui| {
                            ui.add_space(side);
                            card()(&t).show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(WIDTH);
                                    self.start_form(ui);
                                });
                            });
                        });
                    });
                });
            });
    }

    fn start_form(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let entered = |ui: &Ui, response: &egui::Response| {
            response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
        };
        ui.add_enabled_ui(!self.busy, |ui| {
            text_field(
                ui,
                "Tên hiển thị",
                &mut self.settings.name,
                "Ví dụ: Nguyễn Văn An",
                WIDTH,
            );
            if let Some(error) = self.start_error {
                banner(ui, Tone::Error, error);
            }
            ui.add_space(4.0);
            if primary_button(ui, "Tạo phòng", WIDTH).clicked() {
                self.create_room();
            }
            ui.add_space(ds::GAP_COMPACT);
            ui.separator();
            ui.add_space(ds::GAP_COMPACT);
            let response = text_field(
                ui,
                "Mã phòng",
                &mut self.code_input,
                "Nhập mã được chia sẻ",
                WIDTH,
            );
            if response.changed() {
                self.code_error = None;
            }
            if let Some(error) = self.code_error {
                ui.label(RichText::new(error).color(t.bad_fg));
            }
            let submit = entered(ui, &response);
            if secondary_button(ui, "Vào phòng bằng mã", WIDTH).clicked() || submit {
                self.find_room();
            }
        });
        if self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Đang kiểm tra phòng…");
            });
        }
        if self.config.synthetic {
            banner(ui, Tone::Warn, "Chế độ thử: hình và tiếng giả lập.");
        }
    }
}
