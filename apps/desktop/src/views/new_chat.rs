//! New chat dialog with people picker (1:1 and group chats).
use eframe::egui::{
    self, Align, Align2, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use vietmeet_client::v1::User;

use crate::app::App;
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, banner, icon_button, initials, primary_button, secondary_button};

#[derive(Default)]
pub struct NewChatDialog {
    pub open: bool,
    pub query: String,
    pub last_queried: Option<String>,
    pub results: Vec<User>,
    pub loading: bool,
    pub selected: Vec<User>,
    pub group_title: String,
    pub creating: bool,
    pub error: Option<&'static str>,
}

impl NewChatDialog {
    pub fn reset(&mut self) {
        self.open = false;
        self.query.clear();
        self.last_queried = None;
        self.results.clear();
        self.loading = false;
        self.selected.clear();
        self.group_title.clear();
        self.creating = false;
        self.error = None;
    }
}

impl App {
    pub(crate) fn new_chat_dialog(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        // Trigger directory query when dialog opens or search text changes.
        if self.new_chat.last_queried.as_deref() != Some(self.new_chat.query.as_str()) {
            let q = self.new_chat.query.clone();
            self.new_chat.last_queried = Some(q.clone());
            self.search_directory(q);
        }

        let me_id = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();

        let mut close = false;
        let mut start_chat = false;
        let mut remove_idx: Option<usize> = None;
        let mut add_user: Option<User> = None;

        egui::Window::new("Trò chuyện mới")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_LG)
                    .inner_margin(Margin::same(ds::PAD_COMPACT as i8)),
            )
            .show(ui.ctx(), |ui| {
                let width = 420.0;
                ui.set_width(width);

                // Title bar.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Trò chuyện mới")
                            .font(font_bold(ds::TEXT_H2))
                            .color(t.heading),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, "Đóng").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);

                // Selected user chips.
                if !self.new_chat.selected.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (idx, user) in self.new_chat.selected.iter().enumerate() {
                            Frame::new()
                                .fill(t.info_bg)
                                .corner_radius(ds::RADIUS_PILL)
                                .inner_margin(Margin::symmetric(10, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&user.display_name)
                                                .font(font_medium(ds::TEXT_BADGE))
                                                .color(t.info_fg),
                                        );
                                        if ui
                                            .small_button(RichText::new("×").color(t.info_fg))
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(8.0);
                }

                // Group name field when 2+ people are selected.
                if self.new_chat.selected.len() >= 2 {
                    ui.label(
                        RichText::new("Tên nhóm (tuỳ chọn)")
                            .font(font_medium(ds::TEXT_SMALL))
                            .color(t.heading),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_chat.group_title)
                            .hint_text(RichText::new("Ví dụ: Dự án Sen").color(t.muted_fg))
                            .margin(Margin::symmetric(12, 10))
                            .desired_width(width - 24.0)
                            .min_size(vec2(width, ds::TAP_TARGET)),
                    );
                    ui.add_space(8.0);
                }

                // People search box.
                ui.label(
                    RichText::new("Chọn người tham gia")
                        .font(font_medium(ds::TEXT_SMALL))
                        .color(t.heading),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_chat.query)
                        .hint_text(RichText::new("Tìm theo tên hoặc email…").color(t.muted_fg))
                        .margin(Margin::symmetric(12, 10))
                        .desired_width(width - 24.0)
                        .min_size(vec2(width, ds::TAP_TARGET)),
                );
                ui.add_space(8.0);

                // Directory results list.
                egui::ScrollArea::vertical()
                    .id_salt("new_chat_people_scroll")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        if self.new_chat.loading && self.new_chat.results.is_empty() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Đang tìm đồng nghiệp…");
                            });
                            return;
                        }
                        let candidates: Vec<&User> = self
                            .new_chat
                            .results
                            .iter()
                            .filter(|u| {
                                u.id != me_id
                                    && !self.new_chat.selected.iter().any(|s| s.id == u.id)
                            })
                            .collect();
                        if candidates.is_empty() {
                            ui.label(
                                RichText::new("Không tìm thấy người phù hợp.").color(t.muted_fg),
                            );
                            return;
                        }
                        for user in candidates {
                            if person_row(ui, user).clicked() {
                                add_user = Some(user.clone());
                            }
                            ui.add_space(2.0);
                        }
                    });

                if let Some(error) = self.new_chat.error {
                    ui.add_space(8.0);
                    banner(ui, Tone::Error, error);
                }

                ui.add_space(12.0);
                let action_label = if self.new_chat.selected.len() >= 2 {
                    "Tạo nhóm"
                } else {
                    "Bắt đầu trò chuyện"
                };
                let can_submit = !self.new_chat.selected.is_empty() && !self.new_chat.creating;
                ui.horizontal(|ui| {
                    let half = (width - 8.0) / 2.0;
                    if secondary_button(ui, "Hủy", half).clicked() {
                        close = true;
                    }
                    ui.add_enabled_ui(can_submit, |ui| {
                        if primary_button(ui, action_label, half).clicked() {
                            start_chat = true;
                        }
                    });
                });
            });

        if let Some(idx) = remove_idx {
            self.new_chat.selected.remove(idx);
            self.new_chat.error = None;
        }
        if let Some(user) = add_user {
            self.new_chat.selected.push(user);
            self.new_chat.error = None;
        }
        if close {
            self.new_chat.reset();
        } else if start_chat {
            self.submit_new_chat();
        }
    }
}

fn person_row(ui: &mut Ui, user: &User) -> egui::Response {
    let t = Tokens::of(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &user.display_name));
    if response.hovered() {
        ui.painter().rect_filled(rect, ds::RADIUS_SM, t.muted_bg);
    }
    let avatar_center = pos2(rect.left() + 22.0, rect.center().y);
    ui.painter()
        .circle_filled(avatar_center, 16.0, t.primary_strong);
    ui.painter().text(
        avatar_center,
        Align2::CENTER_CENTER,
        initials(&user.display_name),
        font_bold(12.0),
        t.on_primary,
    );
    let text_left = rect.left() + 48.0;
    ui.painter().text(
        pos2(text_left, rect.top() + 8.0),
        Align2::LEFT_TOP,
        &user.display_name,
        font_medium(ds::TEXT_SMALL),
        t.heading,
    );
    ui.painter().text(
        pos2(text_left, rect.top() + 27.0),
        Align2::LEFT_TOP,
        &user.email,
        font_regular(ds::TEXT_BADGE),
        t.muted_fg,
    );
    response
}
