//! Development sign-in screen (M1): display name + email, remembered in config.
use eframe::egui::{self, Align, Key, Layout, RichText, Sense, Ui, vec2};

use crate::app::App;
use crate::fonts::{font_bold, font_regular};
use crate::icons;
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, banner, card, primary_button, secondary_button, text_field};

const WIDTH: f32 = 400.0;

impl App {
    pub(crate) fn signin_screen(&mut self, ui: &mut Ui) {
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
                            RichText::new("Đăng nhập để trò chuyện và họp trực tuyến")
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
                                    self.signin_form(ui);
                                });
                            });
                        });
                    });
                });
            });
    }

    fn signin_form(&mut self, ui: &mut Ui) {
        if let Some(notice) = &self.account.notice {
            banner(ui, Tone::Warn, notice);
            ui.add_space(ds::GAP_COMPACT);
        }
        if self.account.resuming || self.account.exchanging {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.account.resuming {
                    "Đang khôi phục phiên đăng nhập…"
                } else {
                    "Đang đăng nhập bằng F-Eco…"
                });
            });
            return;
        }
        if self.account.browser.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Đang chờ đăng nhập trong trình duyệt…");
            });
            ui.add_space(ds::GAP_COMPACT);
            if secondary_button(ui, "Hủy", WIDTH).clicked() {
                self.cancel_browser_sign_in();
            }
            return;
        }
        if self.account.retry_resume {
            if secondary_button(ui, "Thử lại", WIDTH).clicked() {
                self.resume_session();
            }
            ui.add_space(ds::GAP_COMPACT);
        }
        let browser = self.account.browser_available();
        if browser {
            if primary_button(ui, "Đăng nhập bằng F-Eco", WIDTH).clicked() {
                self.begin_browser_sign_in();
            }
            ui.add_space(ds::GAP_COMPACT);
        }
        if !self.account.dev_form(self.config.fake) {
            if !browser {
                banner(
                    ui,
                    Tone::Info,
                    "Máy chủ này chưa bật phương thức đăng nhập nào. Hãy mở VietMeet từ F-Launcher.",
                );
            }
            return;
        }
        let entered = |ui: &Ui, response: &egui::Response| {
            response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
        };
        ui.add_enabled_ui(!self.signing_in, |ui| {
            let name_resp = text_field(
                ui,
                "Tên hiển thị",
                &mut self.settings.name,
                "Ví dụ: Nguyễn Văn An",
                WIDTH,
            );
            if name_resp.changed() {
                self.signin_error = None;
            }
            ui.add_space(ds::GAP_COMPACT);
            let email_resp = text_field(
                ui,
                "Email",
                &mut self.settings.email,
                "Ví dụ: an@vietsoft.vn",
                WIDTH,
            );
            if email_resp.changed() {
                self.signin_error = None;
            }
            let invite_submitted = if option_env!("VIETMEET_PACKAGED_API_URL").is_some() {
                ui.add_space(ds::GAP_COMPACT);
                let label = ui.label("Mã mời");
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.signin_invite_code)
                            .password(true)
                            .margin(egui::Margin::symmetric(14, 12))
                            .desired_width(WIDTH - 28.0)
                            .min_size(vec2(WIDTH, ds::CONTROL_HEIGHT)),
                    )
                    .labelled_by(label.id);
                if response.changed() {
                    self.signin_error = None;
                }
                entered(ui, &response)
            } else {
                false
            };
            if let Some(error) = self.signin_error {
                ui.add_space(4.0);
                banner(ui, Tone::Error, error);
            }
            ui.add_space(ds::GAP_COMPACT);
            let submit = invite_submitted || entered(ui, &email_resp) || entered(ui, &name_resp);
            if primary_button(ui, "Đăng nhập", WIDTH).clicked() || submit {
                self.sign_in();
            }
        });
        if self.signing_in {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Đang đăng nhập…");
            });
        }
        if self.config.fake {
            ui.add_space(4.0);
            banner(ui, Tone::Info, "Chế độ giả lập (dữ liệu mẫu cục bộ).");
        }
    }
}
