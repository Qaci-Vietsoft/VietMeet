//! Teams-style desktop shell: top bar, 68 px left app bar, collapsible 320 px
//! list pane (< 900 px), and content pane.
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use crate::app::{App, AppTab};
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::{self, Icon};
use crate::markdown::plain_text;
use crate::sync::{ChatStore, ConversationState};
use crate::theme::{Tokens, ds};
use crate::widgets::{elided, icon_button, initials, primary_button, secondary_button};

/// Height of the pinned "Đăng xuất" and "Đóng" under the account menu's scrolling part.
const ACCOUNT_MENU_FOOTER: f32 = 130.0;
/// Width of the left navigation app bar (design.md §1).
pub const APP_BAR_WIDTH: f32 = 68.0;
/// Width of the conversation list pane (design.md §1).
pub const LIST_PANE_WIDTH: f32 = 320.0;
/// Window width below which the list pane collapses (design.md §1).
pub const COLLAPSE_WIDTH: f32 = 900.0;

const TOP_TABS: [(AppTab, Icon, &str); 6] = [
    (AppTab::Activity, Icon::Bell, "Hoạt động"),
    (AppTab::Chat, Icon::Chat, "Trò chuyện"),
    (AppTab::Teams, Icon::Users, "Nhóm"),
    (AppTab::Calendar, Icon::Calendar, "Lịch"),
    (AppTab::Calls, Icon::Phone, "Cuộc gọi"),
    (AppTab::Files, Icon::Folder, "Tệp"),
];

impl App {
    pub(crate) fn shell_screen(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let window_width = ui.ctx().content_rect().width();
        let narrow = window_width < COLLAPSE_WIDTH;
        self.poll_sync_events();
        self.open_pending_join();
        let store = self.sync.as_ref().map(|s| s.snapshot());
        let total_unread = store.as_ref().map_or(0, ChatStore::chat_unread);
        let teams_unread = store.as_ref().map_or(0, ChatStore::channel_unread);
        let activity_unread = store.as_ref().map_or(0, |s| s.activity.unread);
        // Having looked at the feed clears its badge once the user moves on.
        if self.shown_tab == AppTab::Activity
            && self.tab != AppTab::Activity
            && activity_unread > 0
            && store.as_ref().is_some_and(|s| s.activity.loaded)
            && let Some(sync) = &self.sync
        {
            sync.mark_all_activity_read();
        }
        self.shown_tab = self.tab;

        // Top bar: brand / sidebar toggle, search, theme toggle, user avatar.
        egui::Panel::top("shell_topbar")
            .exact_size(ds::TOPBAR_HEIGHT)
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| self.shell_top_bar(ui, narrow));

        // Left app bar: 68 px wide, 6 primary buttons + Cài đặt at bottom.
        egui::Panel::left("shell_app_bar")
            .exact_size(APP_BAR_WIDTH)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(4, 8)),
            )
            .show(ui, |ui| {
                self.app_bar(ui, total_unread, teams_unread, activity_unread)
            });

        // Collapsible list pane (320 px) for Trò chuyện and Nhóm.
        let show_list =
            matches!(self.tab, AppTab::Chat | AppTab::Teams) && (!narrow || self.list_pane_open);
        if show_list {
            let pane_width = if narrow {
                (window_width - APP_BAR_WIDTH).clamp(220.0, LIST_PANE_WIDTH)
            } else {
                LIST_PANE_WIDTH
            };
            egui::Panel::left("shell_list_pane")
                .exact_size(pane_width)
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(t.card)
                        .stroke(Stroke::new(1.0, t.border))
                        .inner_margin(Margin::same(12)),
                )
                .show(ui, |ui| {
                    if self.tab == AppTab::Teams {
                        self.teams_list_pane(ui);
                    } else if let Some(store) = &store {
                        self.chat_list_pane(ui, store, narrow);
                    }
                });
        }

        // Content pane.
        egui::CentralPanel::default()
            .frame(Frame::new().fill(t.bg).inner_margin(Margin::ZERO))
            .show(ui, |ui| match self.tab {
                AppTab::Chat => {
                    if let Some(store) = &store {
                        self.conversation_pane(ui, store);
                    }
                }
                AppTab::Calendar => self.calendar_pane(ui),
                AppTab::Settings => self.settings_pane(ui),
                AppTab::Activity => self.activity_pane(ui, store.as_ref()),
                AppTab::Teams => self.teams_content_pane(ui),
                AppTab::Calls => self.calls_pane(ui),
                AppTab::Files => empty_state(
                    ui,
                    Icon::Folder,
                    "Tệp",
                    "Tệp đã chia sẻ trong các cuộc trò chuyện sẽ hiển thị tại đây.",
                ),
            });

        // Account popover menu.
        if self.show_account_menu {
            self.account_menu_window(ui);
        }

        // Search results (M4).
        self.search_tick(ui.ctx());
        self.search_results_panel(ui, store.as_ref());

        self.team_dialog_window(ui);
        self.schedule_dialog_window(ui);

        // New chat dialog.
        if self.new_chat.open {
            self.new_chat_dialog(ui);
        }
    }

    fn shell_top_bar(&mut self, ui: &mut Ui, narrow: bool) {
        let t = Tokens::of(ui);
        ui.horizontal_centered(|ui| {
            if narrow && matches!(self.tab, AppTab::Chat | AppTab::Teams) {
                let label = if self.list_pane_open {
                    "Ẩn danh sách trò chuyện"
                } else {
                    "Hiện danh sách trò chuyện"
                };
                if icon_button(ui, Icon::Sidebar, label).clicked() {
                    self.list_pane_open = !self.list_pane_open;
                }
            }
            self.brand(ui);

            // Right side first (RTL) so the search bar takes the remaining center space.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let name = self
                    .auth
                    .as_ref()
                    .map(|a| a.user.display_name.as_str())
                    .unwrap_or(&self.settings.name);
                let avatar = avatar_button(ui, name, "Tài khoản");
                if let Some(mine) = &self.presence.mine {
                    crate::views::presence::presence_dot(
                        ui,
                        avatar.rect.center() + vec2(13.0, 13.0),
                        mine.status,
                    );
                }
                self.account_button_rect = Some(avatar.rect);
                if avatar.clicked() {
                    self.show_account_menu = !self.show_account_menu;
                }
                self.theme_toggle(ui);

                // Search input (M4): results open in a list under the box.
                let search_width = (ui.available_width() - 24.0).clamp(140.0, 380.0);
                if search_width >= 140.0 {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .hint_text(RichText::new("Tìm kiếm…").color(t.muted_fg))
                            .margin(Margin::symmetric(12, 10))
                            .desired_width(search_width)
                            .min_size(vec2(search_width, ds::TAP_TARGET)),
                    );
                    self.search_rect = Some(response.rect);
                    if response.changed() {
                        self.search.changed_at = Some(std::time::Instant::now());
                    }
                }
            });
        });
    }

    fn app_bar(&mut self, ui: &mut Ui, total_unread: u64, teams_unread: u64, activity_unread: u64) {
        ui.vertical_centered(|ui| {
            for (tab, icon, label) in TOP_TABS {
                let badge = match tab {
                    AppTab::Chat => total_unread,
                    AppTab::Teams => teams_unread,
                    AppTab::Activity => activity_unread,
                    _ => 0,
                };
                if app_bar_button(ui, icon, label, self.tab == tab, badge).clicked() {
                    self.tab = tab;
                    if tab == AppTab::Calls {
                        self.open_calls_tab();
                    }
                    if matches!(tab, AppTab::Chat | AppTab::Teams)
                        && ui.ctx().content_rect().width() < COLLAPSE_WIDTH
                    {
                        self.list_pane_open = true;
                    }
                }
                ui.add_space(2.0);
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            if app_bar_button(
                ui,
                Icon::Settings,
                "Cài đặt",
                self.tab == AppTab::Settings,
                0,
            )
            .clicked()
            {
                self.tab = AppTab::Settings;
            }
        });
    }

    fn chat_list_pane(&mut self, ui: &mut Ui, store: &ChatStore, narrow: bool) {
        let t = Tokens::of(ui);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Trò chuyện")
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Plus, "Trò chuyện mới").clicked() {
                    self.open_new_chat();
                }
            });
        });
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        // Auto-select the first conversation if none is selected yet (restoring any saved draft).
        // The list keeps its order while the pointer is over it, so a message arriving cannot
        // move the row about to be clicked.
        let latest = store.chat_list_ids();
        let hovering = ui.rect_contains_pointer(ui.max_rect());
        let ids = if hovering {
            crate::sync::hold_order(&self.chat_list_shown, latest)
        } else {
            latest
        };
        self.chat_list_shown = ids.clone();

        if self.selected_conversation.is_none()
            && let Some(first) = ids.first().cloned()
        {
            self.select_conversation(first);
        }

        egui::ScrollArea::vertical()
            .id_salt("chat_list_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                if ids.is_empty() {
                    ui.add_space(ds::GAP);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Chưa có cuộc trò chuyện nào.").color(t.muted_fg));
                        ui.add_space(8.0);
                        if primary_button(ui, "Trò chuyện mới", 220.0).clicked() {
                            self.open_new_chat();
                        }
                    });
                    return;
                }

                let mut picked: Option<(String, u64)> = None;
                for id in &ids {
                    let Some(conv) = store.conversations.get(id) else {
                        continue;
                    };
                    let selected = self.selected_conversation.as_deref() == Some(id.as_str());
                    let status = (conv.summary.kind
                        == vietmeet_client::v1::ConversationKind::Direct)
                        .then(|| conv.members.iter().find(|u| u.id != store.me.id))
                        .flatten()
                        .and_then(|u| self.presence_of(&u.id))
                        .map(|p| p.status);
                    if chat_list_row(ui, conv, &store.me.id, selected, status).clicked() {
                        picked = Some((id.clone(), conv.summary.last_seq));
                    }
                    ui.add_space(4.0);
                }

                if let Some((id, last_seq)) = picked {
                    self.select_conversation(id.clone());
                    if last_seq > 0
                        && let Some(sync) = &self.sync
                    {
                        sync.mark_read(&id, last_seq);
                    }
                    if narrow {
                        self.list_pane_open = false;
                    }
                }
            });
    }

    fn settings_pane(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        egui::ScrollArea::vertical().show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::same(ds::PAD as i8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Cài đặt")
                            .font(font_bold(ds::TEXT_H2))
                            .color(t.heading),
                    );
                    ui.add_space(ds::GAP);
                    if let Some(auth) = &self.auth {
                        let name = auth.user.display_name.clone();
                        let email = auth.user.email.clone();
                        ui.label(
                            RichText::new("Tài khoản hiện tại")
                                .font(font_bold(ds::TEXT_LABEL))
                                .color(t.heading),
                        );
                        ui.label(RichText::new(name).color(t.fg));
                        ui.label(RichText::new(email).color(t.muted_fg));
                        ui.add_space(ds::GAP);
                    }
                    let dark = ui.visuals().dark_mode;
                    let theme_label = if dark {
                        "Chuyển sang giao diện sáng"
                    } else {
                        "Chuyển sang giao diện tối"
                    };
                    if secondary_button(ui, theme_label, 260.0).clicked() {
                        self.set_dark(ui.ctx(), !dark);
                    }
                    ui.add_space(ds::GAP_COMPACT);
                    if secondary_button(ui, "Đăng xuất", 260.0).clicked() {
                        self.sign_out();
                    }
                    self.admin_section(ui);
                });
        });
    }

    fn account_menu_window(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let ctx = ui.ctx().clone();
        let mut close = false;
        let mut do_sign_out = false;
        // A drop-down inside the menu (status expiry) belongs to it: clicks there are not outside.
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        let top = ds::TOPBAR_HEIGHT + 6.0;
        let max_height = (ctx.content_rect().height() - top - 12.0).max(120.0);
        let shown = egui::Window::new("Tài khoản")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_TOP, vec2(-12.0, top))
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS)
                    .inner_margin(Margin::same(16)),
            )
            .show(&ctx, |ui| {
                ui.set_min_width(220.0);
                // The status form scrolls when the window is short; sign-out stays in view.
                egui::ScrollArea::vertical()
                    .max_height((max_height - 32.0 - ACCOUNT_MENU_FOOTER).max(80.0))
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        if let Some(auth) = &self.auth {
                            ui.label(
                                RichText::new(&auth.user.display_name)
                                    .font(font_bold(ds::TEXT_LABEL))
                                    .color(t.heading),
                            );
                            ui.label(
                                RichText::new(&auth.user.email)
                                    .font(font_regular(ds::TEXT_SMALL))
                                    .color(t.muted_fg),
                            );
                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(10.0);
                        }
                        self.status_section(ui);
                    });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);
                if secondary_button(ui, "Đăng xuất", 220.0).clicked() {
                    do_sign_out = true;
                    close = true;
                }
                ui.add_space(6.0);
                if ui.button("Đóng").clicked() {
                    close = true;
                }
            });
        if let Some(shown) = shown {
            let (escape, pressed_at) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.pointer
                        .any_pressed()
                        .then(|| i.pointer.interact_pos())
                        .flatten(),
                )
            });
            let outside = pressed_at.is_some_and(|pos| {
                !popup_was_open
                    && !shown.response.rect.contains(pos)
                    && !self.account_button_rect.is_some_and(|r| r.contains(pos))
            });
            if escape || outside {
                close = true;
            }
        }
        if close {
            self.show_account_menu = false;
        }
        if do_sign_out {
            self.sign_out();
        }
    }
}

fn app_bar_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    active: bool,
    unread: u64,
) -> egui::Response {
    let t = Tokens::of(ui);
    let size = vec2(APP_BAR_WIDTH - 8.0, 52.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, label));
    let fill = if active {
        t.info_bg
    } else if response.hovered() {
        t.muted_bg
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, ds::RADIUS_SM, fill);
    }
    if active {
        let indicator = Rect::from_min_size(
            pos2(rect.left(), rect.top() + 8.0),
            vec2(3.0, rect.height() - 16.0),
        );
        ui.painter()
            .rect_filled(indicator, CornerRadius::same(2), t.primary_strong);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS_SM,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }
    let fg = if active { t.primary_strong } else { t.muted_fg };
    let icon_rect =
        Rect::from_center_size(pos2(rect.center().x, rect.top() + 18.0), Vec2::splat(20.0));
    icons::paint(ui.painter(), icon_rect, icon, fg);
    let galley = elided(ui, label, font_medium(10.5), fg, rect.width() - 4.0);
    let text_pos = pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.bottom() - galley.size().y - 5.0,
    );
    ui.painter().galley(text_pos, galley, fg);

    if unread > 0 {
        let badge_text = if unread > 99 {
            "99+".to_owned()
        } else {
            unread.to_string()
        };
        let badge_center = pos2(rect.right() - 12.0, rect.top() + 12.0);
        let badge_size = vec2(if badge_text.len() > 2 { 24.0 } else { 18.0 }, 18.0);
        let badge_rect = Rect::from_center_size(badge_center, badge_size);
        ui.painter()
            .rect_filled(badge_rect, ds::RADIUS_PILL, t.primary_strong);
        ui.painter().text(
            badge_center,
            Align2::CENTER_CENTER,
            badge_text,
            font_bold(10.0),
            t.on_primary,
        );
    }

    response.on_hover_text(label)
}

fn avatar_button(ui: &mut Ui, name: &str, tooltip: &str) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(ds::TAP_TARGET), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    ui.painter()
        .circle_filled(rect.center(), 17.0, t.primary_strong);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(name),
        font_bold(13.0),
        t.on_primary,
    );
    if response.hovered() || response.has_focus() {
        ui.painter()
            .circle_stroke(rect.center(), 19.0, Stroke::new(2.0, t.primary));
    }
    response.on_hover_text(tooltip)
}

fn chat_list_row(
    ui: &mut Ui,
    conv: &ConversationState,
    me_id: &str,
    selected: bool,
    status: Option<vietmeet_client::v1::PresenceStatus>,
) -> egui::Response {
    let t = Tokens::of(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let title = conv.display_title(me_id);
    let unread = conv.unread_count(me_id);
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &title));

    let fill = if selected {
        t.info_bg
    } else if response.hovered() {
        t.muted_bg
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, ds::RADIUS, fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }

    // Avatar circle.
    let avatar_center = pos2(rect.left() + 26.0, rect.center().y);
    ui.painter()
        .circle_filled(avatar_center, 18.0, t.primary_strong);
    ui.painter().text(
        avatar_center,
        Align2::CENTER_CENTER,
        initials(&title),
        font_bold(13.0),
        t.on_primary,
    );
    if let Some(status) = status {
        crate::views::presence::presence_dot(ui, avatar_center + vec2(13.0, 13.0), status);
    }

    // Reserve right space for unread badge if present.
    let badge_reserve = if unread > 0 { 36.0 } else { 8.0 };
    let text_left = rect.left() + 54.0;
    let text_width = (rect.right() - text_left - badge_reserve).max(40.0);

    let title_font = if unread > 0 {
        font_bold(ds::TEXT_SMALL)
    } else {
        font_medium(ds::TEXT_SMALL)
    };
    let title_galley = elided(ui, &title, title_font, t.heading, text_width);
    ui.painter()
        .galley(pos2(text_left, rect.top() + 11.0), title_galley, t.heading);

    let preview = match &conv.summary.last_message {
        Some(m) if m.deleted => "Tin nhắn đã bị xóa".to_owned(),
        Some(m) => {
            // A message with only attachments has no text excerpt.
            let excerpt = if m.excerpt.trim().is_empty() {
                "Đã gửi một tệp"
            } else {
                m.excerpt.as_str()
            };
            if conv.summary.kind == vietmeet_client::v1::ConversationKind::Group {
                format!("{}: {}", m.author.display_name, plain_text(excerpt))
            } else {
                plain_text(excerpt)
            }
        }
        None => "Chưa có tin nhắn".to_owned(),
    };
    let preview_galley = elided(
        ui,
        &preview,
        font_regular(ds::TEXT_BADGE),
        t.muted_fg,
        text_width,
    );
    ui.painter().galley(
        pos2(text_left, rect.top() + 34.0),
        preview_galley,
        t.muted_fg,
    );

    if unread > 0 {
        let badge_text = if unread > 99 {
            "99+".to_owned()
        } else {
            unread.to_string()
        };
        let badge_center = pos2(rect.right() - 18.0, rect.center().y);
        let badge_w = if badge_text.len() > 2 { 28.0 } else { 22.0 };
        let badge_rect = Rect::from_center_size(badge_center, vec2(badge_w, 20.0));
        ui.painter()
            .rect_filled(badge_rect, ds::RADIUS_PILL, t.primary_strong);
        ui.painter().text(
            badge_center,
            Align2::CENTER_CENTER,
            badge_text,
            font_bold(11.0),
            t.on_primary,
        );
    }

    response
}

pub(crate) fn empty_state(ui: &mut Ui, icon: Icon, title: &str, subtitle: &str) {
    let t = Tokens::of(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(24.0));
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
        icons::paint(ui.painter(), rect, icon, t.muted_fg);
        ui.add_space(ds::GAP_COMPACT);
        ui.label(
            RichText::new(title)
                .font(font_bold(ds::TEXT_H2))
                .color(t.heading),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(subtitle)
                    .font(font_regular(ds::TEXT_SMALL))
                    .color(t.muted_fg),
            )
            .wrap(),
        );
    });
}
