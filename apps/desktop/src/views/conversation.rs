//! Conversation content pane: header + tabs, connection banner, messages with
//! pending/sent/failed states, and the reused PoC IME-safe composer.
use eframe::egui::{
    self, Align, Align2, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use vietmeet_client::v1::ConversationKind;

use crate::app::{App, ConversationTab};
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::sync::{ChatStore, ConversationState, PendingMessage, PendingState, SyncStatus};
use crate::theme::{Tokens, ds};
use crate::views::chat_panel::ime_composer;
use crate::views::shell::empty_state;
use crate::widgets::{Tone, banner, initials, secondary_button};

impl App {
    pub(crate) fn conversation_pane(&mut self, ui: &mut Ui, store: &ChatStore) {
        let t = Tokens::of(ui);
        let Some(conv_id) = self.selected_conversation.clone() else {
            empty_state(
                ui,
                Icon::Chat,
                "Chọn một cuộc trò chuyện",
                "Chọn từ danh sách bên trái hoặc nhấn + để bắt đầu cuộc trò chuyện mới.",
            );
            return;
        };
        let Some(conv) = store.conversations.get(&conv_id) else {
            empty_state(
                ui,
                Icon::Chat,
                "Chọn một cuộc trò chuyện",
                "Cuộc trò chuyện này không còn trong danh sách.",
            );
            return;
        };

        // Mark read automatically if we're viewing a conversation with new messages.
        if conv.unread_count() > 0
            && let Some(sync) = &self.sync
        {
            sync.mark_read(&conv_id, conv.summary.last_seq);
        }

        // Content header + tabs.
        egui::Panel::top("conv_header")
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                self.conversation_header(ui, conv, &store.me.id);
            });

        // If on the placeholder "Tệp" tab, show empty state.
        if self.conv_tab == ConversationTab::Files {
            empty_state(
                ui,
                Icon::Folder,
                "Tệp trong cuộc trò chuyện",
                "Danh sách tệp chia sẻ sẽ có ở mốc tiếp theo.",
            );
            return;
        }

        // Composer docked at the bottom.
        egui::Panel::bottom("conv_composer")
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                let submitted = ime_composer(
                    ui,
                    "v1_chat_composer",
                    &mut self.chat_draft,
                    &mut self.chat_ime,
                );
                if submitted && let Some(sync) = &self.sync {
                    sync.send(&conv_id, &self.chat_draft);
                    self.chat_draft.clear();
                }
            });

        // Connection status banner + message list.
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(t.bg)
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                match store.status {
                    SyncStatus::Reconnecting => {
                        banner(ui, Tone::Warn, "Mất kết nối máy chủ. Đang kết nối lại…");
                        ui.add_space(8.0);
                    }
                    SyncStatus::SessionRevoked => {
                        banner(
                            ui,
                            Tone::Error,
                            "Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại.",
                        );
                        ui.add_space(6.0);
                        if secondary_button(ui, "Đăng nhập lại", 200.0).clicked() {
                            self.sign_out();
                        }
                        ui.add_space(8.0);
                    }
                    SyncStatus::Connecting => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Đang đồng bộ tin nhắn…").color(t.muted_fg));
                        });
                        ui.add_space(8.0);
                    }
                    SyncStatus::Online => {}
                }

                self.message_list(ui, conv, &store.me.id);
            });
    }

    fn conversation_header(&mut self, ui: &mut Ui, conv: &ConversationState, me_id: &str) {
        let t = Tokens::of(ui);
        let title = conv.display_title(me_id);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            ui.painter()
                .circle_filled(rect.center(), 18.0, t.primary_strong);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                initials(&title),
                font_bold(13.0),
                t.on_primary,
            );
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(&title)
                        .font(font_bold(ds::TEXT_H3))
                        .color(t.heading),
                );
                let subtitle = match conv.summary.kind {
                    ConversationKind::Group => {
                        format!("{} thành viên", conv.summary.member_count)
                    }
                    ConversationKind::Direct => conv
                        .members
                        .iter()
                        .find(|u| u.id != me_id)
                        .map(|u| u.email.clone())
                        .unwrap_or_else(|| "Trò chuyện 1:1".into()),
                    ConversationKind::Channel => "Kênh".into(),
                    ConversationKind::Meeting => "Cuộc họp".into(),
                };
                ui.label(
                    RichText::new(subtitle)
                        .font(font_regular(ds::TEXT_BADGE))
                        .color(t.muted_fg),
                );
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (tab, label) in [
                (ConversationTab::Messages, "Trò chuyện"),
                (ConversationTab::Files, "Tệp"),
            ] {
                if tab_button(ui, label, self.conv_tab == tab).clicked() {
                    self.conv_tab = tab;
                }
            }
        });
    }

    fn message_list(&mut self, ui: &mut Ui, conv: &ConversationState, me_id: &str) {
        let t = Tokens::of(ui);
        let mut retry_id: Option<String> = None;
        let mut delete_id: Option<String> = None;
        let last_own_id = conv
            .messages
            .iter()
            .rev()
            .find(|m| m.author.id == me_id && !m.deleted)
            .map(|m| m.id.as_str());

        egui::ScrollArea::vertical()
            .id_salt(("v1_messages", &conv.summary.id))
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if conv.messages.is_empty() && conv.pending.is_empty() {
                    ui.add_space(ds::GAP);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Chưa có tin nhắn. Hãy gửi lời chào đầu tiên!")
                                .color(t.muted_fg),
                        );
                    });
                    return;
                }

                let mut prev_author: Option<&str> = None;
                for msg in &conv.messages {
                    let mine = msg.author.id == me_id;
                    if prev_author != Some(msg.author.id.as_str()) {
                        ui.add_space(8.0);
                        let author_label = if mine {
                            "Bạn"
                        } else {
                            &msg.author.display_name
                        };
                        ui.with_layout(
                            if mine {
                                Layout::right_to_left(Align::Min)
                            } else {
                                Layout::left_to_right(Align::Min)
                            },
                            |ui| {
                                ui.label(
                                    RichText::new(author_label)
                                        .font(font_medium(ds::TEXT_BADGE))
                                        .color(t.muted_fg),
                                );
                            },
                        );
                    }
                    prev_author = Some(msg.author.id.as_str());

                    let show_sent = mine && last_own_id == Some(msg.id.as_str());
                    message_bubble(ui, msg, mine, show_sent);
                    ui.add_space(4.0);
                }

                for pending in &conv.pending {
                    let (retry, remove) = pending_bubble(ui, pending);
                    if retry {
                        retry_id = Some(pending.client_id.clone());
                    }
                    if remove {
                        delete_id = Some(pending.client_id.clone());
                    }
                    ui.add_space(4.0);
                }
            });

        if let Some(cid) = retry_id
            && let Some(sync) = &self.sync
        {
            sync.retry(&conv.summary.id, &cid);
        }
        if let Some(cid) = delete_id
            && let Some(sync) = &self.sync
        {
            sync.remove_failed(&conv.summary.id, &cid);
        }
    }
}

fn tab_button(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let t = Tokens::of(ui);
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        if active {
            font_bold(ds::TEXT_SMALL)
        } else {
            font_medium(ds::TEXT_SMALL)
        },
        if active { t.primary_strong } else { t.muted_fg },
    );
    let width = (galley.size().x + 24.0).max(72.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, ds::TAP_TARGET), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Tab, true, label));
    if response.hovered() {
        ui.painter().rect_filled(rect, ds::RADIUS_SM, t.muted_bg);
    }
    let text_pos = pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    let fg = if active { t.primary_strong } else { t.muted_fg };
    ui.painter().galley(text_pos, galley, fg);
    if active {
        let bar = egui::Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.bottom() - 3.0),
            pos2(rect.right() - 8.0, rect.bottom()),
        );
        ui.painter()
            .rect_filled(bar, egui::CornerRadius::same(2), t.primary_strong);
    }
    response
}

fn message_bubble(ui: &mut Ui, msg: &vietmeet_client::v1::Message, mine: bool, show_sent: bool) {
    let t = Tokens::of(ui);
    let max_w = (ui.available_width() * 0.72).clamp(180.0, 560.0);
    let (fill, color) = if msg.deleted {
        (t.muted_bg, t.muted_fg)
    } else if mine {
        (t.info_bg, t.info_fg)
    } else {
        (t.card, t.heading)
    };
    ui.with_layout(
        if mine {
            Layout::right_to_left(Align::Min)
        } else {
            Layout::left_to_right(Align::Min)
        },
        |ui| {
            Frame::new()
                .fill(fill)
                .stroke(if mine {
                    Stroke::NONE
                } else {
                    Stroke::new(1.0, t.border)
                })
                .corner_radius(ds::RADIUS)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width(max_w);
                    ui.vertical(|ui| {
                        if msg.deleted {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Tin nhắn đã bị xóa")
                                        .italics()
                                        .color(t.muted_fg),
                                )
                                .wrap(),
                            );
                        } else {
                            ui.add(egui::Label::new(RichText::new(&msg.body).color(color)).wrap());
                        }
                        if msg.edited_at.is_some() || show_sent {
                            ui.horizontal(|ui| {
                                if msg.edited_at.is_some() {
                                    ui.label(
                                        RichText::new("Đã chỉnh sửa").small().color(t.muted_fg),
                                    );
                                }
                                if show_sent {
                                    ui.label(RichText::new("Đã gửi").small().color(t.muted_fg));
                                }
                            });
                        }
                    });
                });
        },
    );
}

fn pending_bubble(ui: &mut Ui, pending: &PendingMessage) -> (bool, bool) {
    let t = Tokens::of(ui);
    let max_w = (ui.available_width() * 0.72).clamp(180.0, 560.0);
    let failed = matches!(pending.state, PendingState::Failed { .. });
    let (fill, color) = if failed {
        (t.bad_bg, t.bad_fg)
    } else {
        (t.info_bg, t.info_fg)
    };
    let mut retry = false;
    let mut remove = false;

    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        Frame::new()
            .fill(fill)
            .corner_radius(ds::RADIUS)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(&pending.body).color(color)).wrap());
                    match &pending.state {
                        PendingState::Pending => {
                            ui.label(RichText::new("Đang gửi…").small().color(t.muted_fg));
                        }
                        PendingState::Failed { reason, .. } => {
                            ui.label(RichText::new(*reason).small().color(t.bad_fg));
                            ui.horizontal(|ui| {
                                if ui.button("Thử lại").clicked() {
                                    retry = true;
                                }
                                if ui.button("Xóa").clicked() {
                                    remove = true;
                                }
                            });
                        }
                    }
                });
            });
    });

    (retry, remove)
}
