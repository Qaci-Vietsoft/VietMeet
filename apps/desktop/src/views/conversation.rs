//! Conversation content pane: header + tabs + pinned list, connection/notice banners,
//! rich Markdown messages with quotes, reactions, pins, `@` mention picker, and IME-safe composer.
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Frame, Key, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use vietmeet_client::v1::{Attachment, ConversationKind, Message, MessageQuote, User};

use crate::app::{App, ConversationTab};
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::markdown::{
    active_mention_query, extract_mentions, fold_vi, insert_mention, plain_mentions, plain_text,
    render_markdown,
};
use crate::sync::{ChatStore, ConversationState, PendingMessage, PendingState, SyncStatus};
use crate::theme::{Tokens, ds};
use crate::views::chat_panel::ime_composer;
use crate::views::files::{AttachAction, attachment_rows};
use crate::views::shell::empty_state;
use crate::widgets::{Tone, banner, initials, primary_button, secondary_button};
use vietmeet_client::v1::REACTION_EMOJI;

enum MessageAction {
    ToggleReaction { message_id: String, emoji: String },
    OpenReactionPicker { message_id: String },
    Reply { quote: MessageQuote },
    SetPin { message_id: String, pin: bool },
    JumpTo { message_id: String },
    StartEdit { message_id: String, body: String },
    Download(Attachment),
    OpenFile(Attachment),
    SaveEdit { message_id: String, body: String },
    CancelEdit,
    Delete { message_id: String },
    OpenVersionHistory { message_id: String },
}

use crate::views::presence::{presence_dot, presence_text};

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
        if let Some(sync) = &self.sync {
            sync.mark_read_if_unread(&conv_id);
        }

        // Expire temporary highlight after 2 seconds.
        if let Some((_, at)) = &self.highlighted_message
            && at.elapsed() > Duration::from_secs(2)
        {
            self.highlighted_message = None;
        }

        // Content header + tabs + pinned button.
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

        self.attach_dialog(ui);
        if self.conv_tab == ConversationTab::Files {
            let last_seq = Some(conv.summary.last_seq);
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(t.bg)
                        .inner_margin(Margin::symmetric(16, 12)),
                )
                .show(ui, |ui| self.files_tab(ui, &conv_id, last_seq));
            return;
        }
        self.take_dropped_files(ui, &conv_id, false);

        // Composer docked at the bottom (with reply quote preview + @mention popup).
        egui::Panel::bottom("conv_composer")
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                self.rich_composer(ui, &conv_id, &conv.members);
            });

        // Connection status banner, pinned drawer, notice banner, and message list.
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(t.bg)
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                match store.status {
                    SyncStatus::Reconnecting => {
                        banner(
                            ui,
                            Tone::Warn,
                            "Đang ngoại tuyến — hiển thị tin nhắn đã lưu trên máy. Tin nhắn mới sẽ được gửi khi có mạng.",
                        );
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

                if let Some(notice) = &store.notice {
                    ui.horizontal(|ui| {
                        banner(ui, Tone::Warn, notice);
                        if ui.button("Đóng").clicked()
                            && let Some(sync) = &self.sync
                        {
                            sync.clear_notice();
                        }
                    });
                    ui.add_space(8.0);
                }

                if self.show_pins {
                    self.pinned_list_panel(ui, &conv_id, conv);
                    ui.add_space(8.0);
                }

                if let Some(history_msg_id) = self.version_history_for.clone() {
                    self.version_history_panel(ui, conv, &history_msg_id);
                    ui.add_space(8.0);
                }

                self.message_list(ui, conv, &store.me.id);
            });
    }

    fn conversation_header(&mut self, ui: &mut Ui, conv: &ConversationState, me_id: &str) {
        let t = Tokens::of(ui);
        let title = conv.display_title(me_id);
        let pinned_count = conv.pinned_messages().len();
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
            let peer = (conv.summary.kind == ConversationKind::Direct)
                .then(|| {
                    conv.members
                        .iter()
                        .find(|u| u.id != me_id)
                        .map(|u| u.id.clone())
                })
                .flatten();
            let peer_presence = peer.and_then(|id| self.presence_of(&id).cloned());
            if let Some(p) = &peer_presence {
                presence_dot(ui, rect.right_bottom() - vec2(5.0, 5.0), p.status);
            }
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
                    ConversationKind::Direct => match &peer_presence {
                        Some(p) => presence_text(p),
                        None => conv
                            .members
                            .iter()
                            .find(|u| u.id != me_id)
                            .map(|u| u.email.clone())
                            .unwrap_or_else(|| "Trò chuyện 1:1".into()),
                    },
                    ConversationKind::Channel => "Kênh".into(),
                    ConversationKind::Meeting => "Cuộc họp".into(),
                };
                ui.label(
                    RichText::new(subtitle)
                        .font(font_regular(ds::TEXT_BADGE))
                        .color(t.muted_fg),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let pin_label = if pinned_count > 0 {
                    format!("Đã ghim ({pinned_count})")
                } else {
                    "Đã ghim".to_owned()
                };
                let btn = egui::Button::new(
                    RichText::new(&pin_label)
                        .font(font_medium(ds::TEXT_BADGE))
                        .color(if self.show_pins {
                            t.primary_strong
                        } else {
                            t.heading
                        }),
                )
                .fill(if self.show_pins {
                    t.info_bg
                } else {
                    t.muted_bg
                })
                .stroke(Stroke::new(
                    1.0,
                    if self.show_pins {
                        t.primary_strong
                    } else {
                        t.border
                    },
                ))
                .corner_radius(ds::RADIUS_SM)
                .min_size(vec2(76.0, 34.0));
                if ui.add(btn).clicked() {
                    self.show_pins = !self.show_pins;
                }
                self.chat_call_buttons(ui, &conv.summary.id, conv.summary.kind);
                let muted = conv.summary.muted;
                let mute_label = if muted {
                    "Bật thông báo"
                } else {
                    "Tắt thông báo"
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(mute_label)
                                .font(font_medium(ds::TEXT_BADGE))
                                .color(t.heading),
                        )
                        .fill(t.muted_bg)
                        .stroke(Stroke::new(1.0, t.border))
                        .corner_radius(ds::RADIUS_SM)
                        .min_size(vec2(110.0, 34.0)),
                    )
                    .clicked()
                {
                    let id = conv.summary.id.clone();
                    self.set_conversation_muted(&id, !muted);
                }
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

    fn pinned_list_panel(&mut self, ui: &mut Ui, conv_id: &str, conv: &ConversationState) {
        let t = Tokens::of(ui);
        let pinned = conv.pinned_messages();
        let mut unpin_id: Option<String> = None;
        let mut jump_id: Option<String> = None;

        Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(ds::RADIUS)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Tin nhắn đã ghim ({})", pinned.len()))
                            .font(font_bold(ds::TEXT_SMALL))
                            .color(t.heading),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Đóng").clicked() {
                            self.show_pins = false;
                        }
                    });
                });
                ui.add_space(6.0);
                if pinned.is_empty() {
                    ui.label(
                        RichText::new("Chưa có tin nhắn nào được ghim.")
                            .font(font_regular(ds::TEXT_BADGE))
                            .color(t.muted_fg),
                    );
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(("pinned_list", conv_id))
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for msg in &pinned {
                            Frame::new()
                                .fill(t.muted_bg)
                                .corner_radius(ds::RADIUS_SM)
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(&msg.author.display_name)
                                                    .font(font_bold(ds::TEXT_BADGE))
                                                    .color(t.heading),
                                            );
                                            let excerpt: String =
                                                plain_text(&msg.body).chars().take(100).collect();
                                            ui.label(
                                                RichText::new(excerpt)
                                                    .font(font_regular(ds::TEXT_BADGE))
                                                    .color(t.fg),
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ui.small_button("Bỏ ghim").clicked() {
                                                    unpin_id = Some(msg.id.clone());
                                                }
                                                if ui.small_button("Đi tới").clicked() {
                                                    jump_id = Some(msg.id.clone());
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
            });

        if let Some(id) = unpin_id
            && let Some(sync) = &self.sync
        {
            sync.set_pin(conv_id, &id, false);
        }
        if let Some(id) = jump_id {
            self.scroll_to_message = Some(id.clone());
            self.highlighted_message = Some((id, Instant::now()));
            self.show_pins = false;
        }
    }

    fn rich_composer(&mut self, ui: &mut Ui, conv_id: &str, members: &[User]) {
        let t = Tokens::of(ui);

        // Reply-with-quote bar above composer.
        if let Some(quote) = self.replying_to.clone() {
            Frame::new()
                .fill(t.muted_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(ds::RADIUS_SM)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Đang trả lời {}",
                                    quote.author.display_name
                                ))
                                .font(font_bold(ds::TEXT_BADGE))
                                .color(t.primary_strong),
                            );
                            let preview = if quote.deleted {
                                "Tin nhắn đã bị xóa".to_owned()
                            } else {
                                plain_text(&quote.excerpt)
                            };
                            ui.label(
                                RichText::new(preview)
                                    .font(font_regular(ds::TEXT_BADGE))
                                    .color(t.muted_fg),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Hủy trả lời").clicked() {
                                self.replying_to = None;
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        // `@` suggestion popup for conversation members.
        let mut mention_accepted = false;
        if let Some((at_pos, query)) = active_mention_query(&self.chat_draft) {
            let folded = fold_vi(query);
            let matches: Vec<&User> = members
                .iter()
                .filter(|u| {
                    folded.is_empty()
                        || fold_vi(&u.display_name).contains(&folded)
                        || fold_vi(&u.email).contains(&folded)
                })
                .take(6)
                .collect();

            if !matches.is_empty() {
                if self.mention_selection >= matches.len() {
                    self.mention_selection = 0;
                }
                if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                    self.mention_selection = (self.mention_selection + 1) % matches.len();
                }
                if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                    self.mention_selection = if self.mention_selection == 0 {
                        matches.len() - 1
                    } else {
                        self.mention_selection - 1
                    };
                }
                let tab_pick = ui.input(|i| i.key_pressed(Key::Tab));
                let mut picked_member: Option<(String, String)> = None;
                if tab_pick {
                    let m = matches[self.mention_selection];
                    picked_member = Some((m.display_name.clone(), m.id.clone()));
                }

                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_SM)
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Nhắc tên thành viên")
                                .font(font_medium(ds::TEXT_BADGE))
                                .color(t.muted_fg),
                        );
                        ui.add_space(4.0);
                        for (idx, member) in matches.iter().enumerate() {
                            let selected = idx == self.mention_selection;
                            let btn = egui::Button::new(
                                RichText::new(format!(
                                    "{}  ({})",
                                    member.display_name, member.email
                                ))
                                .font(if selected {
                                    font_bold(ds::TEXT_SMALL)
                                } else {
                                    font_regular(ds::TEXT_SMALL)
                                })
                                .color(if selected {
                                    t.primary_strong
                                } else {
                                    t.heading
                                }),
                            )
                            .fill(if selected { t.info_bg } else { t.card })
                            .stroke(Stroke::NONE)
                            .corner_radius(ds::RADIUS_SM);
                            if ui.add(btn).clicked() {
                                picked_member =
                                    Some((member.display_name.clone(), member.id.clone()));
                            }
                        }
                    });
                ui.add_space(6.0);

                if let Some((name, id)) = picked_member {
                    insert_mention(&mut self.chat_draft, at_pos, &name, &id);
                    self.mention_selection = 0;
                    mention_accepted = true;
                }
            }
        }

        self.file_notice_bar(ui);
        self.attachment_chips(ui, conv_id);
        let before_draft = self.chat_draft.clone();
        let mut attach_clicked = false;
        let mut type_path_clicked = false;
        let mut send_files_clicked = false;
        let has_files = self.has_staged(conv_id);
        let submitted_text = ui
            .horizontal_top(|ui| {
                let width = (ui.available_width() - 160.0).max(120.0);
                let submitted = ui
                    .allocate_ui(egui::vec2(width, 0.0), |ui| {
                        ime_composer(
                            ui,
                            "v1_chat_composer",
                            &mut self.chat_draft,
                            &mut self.chat_ime,
                            mention_accepted,
                        )
                    })
                    .inner;
                ui.vertical(|ui| {
                    attach_clicked = secondary_button(ui, "Đính kèm", 140.0).clicked();
                    if ui
                        .add_sized(vec2(140.0, 24.0), egui::Button::new("Gõ đường dẫn").small())
                        .clicked()
                    {
                        type_path_clicked = true;
                    }
                    if has_files {
                        send_files_clicked = primary_button(ui, "Gửi tệp", 140.0).clicked();
                    }
                });
                submitted
            })
            .inner;
        if attach_clicked {
            self.pick_files(conv_id, false);
        }
        if type_path_clicked {
            self.files.dialog_seen = false;
            self.files.path_dialog = Some((conv_id.to_owned(), String::new()));
        }
        let submitted = submitted_text || send_files_clicked;
        if submitted && has_files && !mention_accepted {
            let body = self.chat_draft.clone();
            if self.send_staged(conv_id, &body) {
                self.chat_draft.clear();
                self.draft_dirty_since = None;
            }
        } else if submitted
            && !mention_accepted
            && let Some(sync) = &self.sync
        {
            let mentions = extract_mentions(&self.chat_draft);
            let reply_to_id = self.replying_to.take().map(|q| q.message_id);
            sync.send_rich(conv_id, &self.chat_draft, reply_to_id, mentions);
            self.chat_draft.clear();
            self.draft_dirty_since = None;
            self.mention_selection = 0;
        } else if self.chat_draft != before_draft {
            self.draft_dirty_since = Some((conv_id.to_owned(), Instant::now()));
            ui.ctx().request_repaint_after(Duration::from_millis(520));
        }
    }

    fn version_history_panel(&mut self, ui: &mut Ui, conv: &ConversationState, message_id: &str) {
        let t = Tokens::of(ui);
        let Some(msg) = conv.messages.iter().find(|m| m.id == message_id) else {
            self.version_history_for = None;
            return;
        };
        if msg.deleted {
            self.version_history_for = None;
            return;
        }
        let previous = self
            .local_store
            .as_ref()
            .map(|ls| ls.list_message_versions(message_id))
            .unwrap_or_default();

        Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(ds::RADIUS)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Lịch sử chỉnh sửa ({})", previous.len() + 1))
                            .font(font_bold(ds::TEXT_SMALL))
                            .color(t.heading),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Đóng").clicked() {
                            self.version_history_for = None;
                        }
                    });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt(("version_history", message_id))
                    .max_height(180.0)
                    .show(ui, |ui| {
                        // Current version first.
                        let current_ts =
                            msg.edited_at.as_deref().unwrap_or(msg.created_at.as_str());
                        version_row(ui, "Hiện tại", current_ts, &plain_mentions(&msg.body));
                        ui.add_space(4.0);
                        // Stored previous versions newest first.
                        for (idx, ver) in previous.iter().enumerate() {
                            let label = format!("Phiên bản trước #{}", previous.len() - idx);
                            version_row(ui, &label, &ver.recorded_at, &plain_mentions(&ver.body));
                            ui.add_space(4.0);
                        }
                    });
            });
    }

    fn message_list(&mut self, ui: &mut Ui, conv: &ConversationState, me_id: &str) {
        let t = Tokens::of(ui);
        let mut retry_id: Option<String> = None;
        let mut delete_id: Option<String> = None;
        let mut actions: Vec<MessageAction> = Vec::new();
        let last_own_id = conv
            .messages
            .iter()
            .rev()
            .find(|m| m.author.id == me_id && !m.deleted)
            .map(|m| m.id.as_str());
        let highlighted_id = self.highlighted_message.as_ref().map(|(id, _)| id.as_str());
        let mut scroll_target = self.scroll_to_message.clone();
        let picker_for = self.reaction_picker_for.clone();
        let mut editing = self.editing_message.clone();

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
                    let is_highlighted = highlighted_id == Some(msg.id.as_str());
                    let picker_open = picker_for.as_deref() == Some(msg.id.as_str());
                    let edit_buf = editing
                        .as_mut()
                        .and_then(|(id, buf)| if id == &msg.id { Some(buf) } else { None });
                    let response = message_bubble(
                        ui,
                        msg,
                        mine,
                        show_sent,
                        is_highlighted,
                        picker_open,
                        edit_buf,
                        &mut actions,
                    );
                    if scroll_target.as_deref() == Some(msg.id.as_str()) {
                        response.scroll_to_me(Some(Align::Center));
                        scroll_target = None;
                    }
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

        self.scroll_to_message = scroll_target;
        self.editing_message = editing;

        for action in actions {
            match action {
                MessageAction::ToggleReaction { message_id, emoji } => {
                    if let Some(sync) = &self.sync {
                        sync.toggle_reaction(&conv.summary.id, &message_id, &emoji);
                    }
                    self.reaction_picker_for = None;
                }
                MessageAction::OpenReactionPicker { message_id } => {
                    if self.reaction_picker_for.as_deref() == Some(message_id.as_str()) {
                        self.reaction_picker_for = None;
                    } else {
                        self.reaction_picker_for = Some(message_id);
                    }
                }
                MessageAction::Reply { quote } => {
                    self.replying_to = Some(quote);
                }
                MessageAction::SetPin { message_id, pin } => {
                    if let Some(sync) = &self.sync {
                        sync.set_pin(&conv.summary.id, &message_id, pin);
                    }
                }
                MessageAction::JumpTo { message_id } => {
                    self.scroll_to_message = Some(message_id.clone());
                    self.highlighted_message = Some((message_id, Instant::now()));
                }
                MessageAction::OpenFile(a) => {
                    self.conv_tab = ConversationTab::Files;
                    self.open_file_detail(
                        &conv.summary.id,
                        &a.file_id,
                        &a.name,
                        &a.mime,
                        a.size,
                        a.version,
                    );
                }
                MessageAction::Download(a) => {
                    self.download_file(&a.file_id, a.version, &a.name, a.size);
                }
                MessageAction::StartEdit { message_id, body } => {
                    self.editing_message = Some((message_id, body));
                }
                MessageAction::SaveEdit { message_id, body } => {
                    if let Some(sync) = &self.sync {
                        sync.edit_message(&conv.summary.id, &message_id, &body);
                    }
                    self.editing_message = None;
                }
                MessageAction::CancelEdit => {
                    self.editing_message = None;
                }
                MessageAction::Delete { message_id } => {
                    if let Some(sync) = &self.sync {
                        sync.delete_message(&conv.summary.id, &message_id);
                    }
                    if self.editing_message.as_ref().map(|(id, _)| id.as_str())
                        == Some(message_id.as_str())
                    {
                        self.editing_message = None;
                    }
                    if self.version_history_for.as_deref() == Some(message_id.as_str()) {
                        self.version_history_for = None;
                    }
                }
                MessageAction::OpenVersionHistory { message_id } => {
                    if self.version_history_for.as_deref() == Some(message_id.as_str()) {
                        self.version_history_for = None;
                    } else {
                        self.version_history_for = Some(message_id);
                    }
                }
            }
        }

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

fn version_row(ui: &mut Ui, label: &str, timestamp: &str, body: &str) {
    let t = Tokens::of(ui);
    Frame::new()
        .fill(t.muted_bg)
        .corner_radius(ds::RADIUS_SM)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(label)
                        .font(font_bold(ds::TEXT_BADGE))
                        .color(t.primary_strong),
                );
                ui.label(
                    RichText::new(timestamp)
                        .font(font_regular(ds::TEXT_BADGE))
                        .color(t.muted_fg),
                );
            });
            ui.add(
                egui::Label::new(
                    RichText::new(body)
                        .font(font_regular(ds::TEXT_SMALL))
                        .color(t.fg),
                )
                .wrap(),
            );
        });
}

#[allow(clippy::too_many_arguments)]
fn message_bubble(
    ui: &mut Ui,
    msg: &Message,
    mine: bool,
    show_sent: bool,
    highlighted: bool,
    picker_open: bool,
    edit_buf: Option<&mut String>,
    actions: &mut Vec<MessageAction>,
) -> egui::Response {
    let t = Tokens::of(ui);
    let max_w = (ui.available_width() * 0.72).clamp(180.0, 560.0);
    let (fill, color) = if msg.deleted {
        (t.muted_bg, t.muted_fg)
    } else if mine {
        (t.info_bg, t.info_fg)
    } else {
        (t.card, t.heading)
    };
    let stroke = if highlighted {
        Stroke::new(2.0, t.primary_strong)
    } else if mine {
        Stroke::NONE
    } else {
        Stroke::new(1.0, t.border)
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
                .stroke(stroke)
                .corner_radius(ds::RADIUS)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width(max_w);
                    ui.vertical(|ui| {
                        if msg.pinned && !msg.deleted {
                            ui.label(
                                RichText::new("Đã ghim")
                                    .font(font_medium(ds::TEXT_BADGE))
                                    .color(t.primary_strong),
                            );
                            ui.add_space(2.0);
                        }

                        // Reply quote block.
                        if !msg.deleted
                            && let Some(quote) = &msg.reply_to
                        {
                            let quote_frame = Frame::new()
                                .fill(t.muted_bg)
                                .stroke(Stroke::new(1.0, t.border))
                                .corner_radius(ds::RADIUS_SM)
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&quote.author.display_name)
                                            .font(font_bold(ds::TEXT_BADGE))
                                            .color(t.primary_strong),
                                    );
                                    if quote.deleted {
                                        ui.label(
                                            RichText::new("Tin nhắn đã bị xóa")
                                                .italics()
                                                .font(font_regular(ds::TEXT_BADGE))
                                                .color(t.muted_fg),
                                        );
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(plain_text(&quote.excerpt))
                                                    .font(font_regular(ds::TEXT_BADGE))
                                                    .color(t.fg),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                            if quote_frame.response.interact(Sense::click()).clicked() {
                                actions.push(MessageAction::JumpTo {
                                    message_id: quote.message_id.clone(),
                                });
                            }
                            ui.add_space(4.0);
                        }

                        // Message body (deleted placeholder, inline edit box, or Markdown).
                        if msg.deleted {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Tin nhắn đã bị xóa")
                                        .italics()
                                        .color(t.muted_fg),
                                )
                                .wrap(),
                            );
                        } else if let Some(buf) = edit_buf {
                            ui.add(
                                egui::TextEdit::multiline(buf)
                                    .desired_rows(2)
                                    .desired_width(max_w - 24.0),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.small_button("Lưu").clicked() {
                                    actions.push(MessageAction::SaveEdit {
                                        message_id: msg.id.clone(),
                                        body: buf.clone(),
                                    });
                                }
                                if ui.small_button("Hủy").clicked() {
                                    actions.push(MessageAction::CancelEdit);
                                }
                            });
                        } else {
                            if !msg.body.is_empty() {
                                render_markdown(ui, &msg.body, &msg.mentions, color);
                            }
                            match attachment_rows(ui, &msg.attachments, color) {
                                Some(AttachAction::Download(a)) => {
                                    actions.push(MessageAction::Download(a));
                                }
                                Some(AttachAction::Open(a)) => {
                                    actions.push(MessageAction::OpenFile(a));
                                }
                                None => {}
                            }
                        }

                        // Reaction pills.
                        if !msg.deleted && !msg.reactions.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for r in &msg.reactions {
                                    let pill_fill = if r.mine { t.info_bg } else { t.muted_bg };
                                    let pill_stroke = if r.mine {
                                        Stroke::new(1.0, t.primary_strong)
                                    } else {
                                        Stroke::new(1.0, t.border)
                                    };
                                    let pill_fg = if r.mine { t.primary_strong } else { t.fg };
                                    let label = format!("{} {}", r.emoji, r.count);
                                    let btn = egui::Button::new(
                                        RichText::new(&label)
                                            .font(font_medium(ds::TEXT_BADGE))
                                            .color(pill_fg),
                                    )
                                    .fill(pill_fill)
                                    .stroke(pill_stroke)
                                    .corner_radius(ds::RADIUS_PILL);
                                    if ui.add(btn).clicked() {
                                        actions.push(MessageAction::ToggleReaction {
                                            message_id: msg.id.clone(),
                                            emoji: r.emoji.clone(),
                                        });
                                    }
                                }
                            });
                        }

                        // Footer metadata + subtle message actions.
                        if !msg.deleted {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if msg.edited_at.is_some()
                                    && ui
                                        .small_button("Đã chỉnh sửa")
                                        .on_hover_text("Xem lịch sử chỉnh sửa")
                                        .clicked()
                                {
                                    actions.push(MessageAction::OpenVersionHistory {
                                        message_id: msg.id.clone(),
                                    });
                                }
                                if show_sent {
                                    ui.label(RichText::new("Đã gửi").small().color(t.muted_fg));
                                }
                                if ui.small_button("Cảm xúc").clicked() {
                                    actions.push(MessageAction::OpenReactionPicker {
                                        message_id: msg.id.clone(),
                                    });
                                }
                                if ui.small_button("Trả lời").clicked() {
                                    actions.push(MessageAction::Reply {
                                        quote: MessageQuote {
                                            message_id: msg.id.clone(),
                                            author: msg.author.clone(),
                                            excerpt: msg.body.chars().take(120).collect(),
                                            deleted: false,
                                        },
                                    });
                                }
                                // Less-used actions sit in a "…" menu so the row stays on one line.
                                let (more, _) = egui::containers::menu::MenuButton::from_button(
                                    egui::Button::new("…").small(),
                                )
                                .ui(ui, |ui| {
                                    let pin_text = if msg.pinned { "Bỏ ghim" } else { "Ghim" };
                                    if ui.button(pin_text).clicked() {
                                        actions.push(MessageAction::SetPin {
                                            message_id: msg.id.clone(),
                                            pin: !msg.pinned,
                                        });
                                        ui.close();
                                    }
                                    if mine {
                                        if ui.button("Sửa").clicked() {
                                            actions.push(MessageAction::StartEdit {
                                                message_id: msg.id.clone(),
                                                body: msg.body.clone(),
                                            });
                                            ui.close();
                                        }
                                        if ui.button("Xóa").clicked() {
                                            actions.push(MessageAction::Delete {
                                                message_id: msg.id.clone(),
                                            });
                                            ui.close();
                                        }
                                    }
                                });
                                more.on_hover_text("Thêm");
                            });
                        }

                        // Reaction picker popover row.
                        if picker_open && !msg.deleted {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(t.card)
                                .stroke(Stroke::new(1.0, t.border))
                                .corner_radius(ds::RADIUS_PILL)
                                .inner_margin(Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for emoji in REACTION_EMOJI {
                                            if ui.small_button(emoji).clicked() {
                                                actions.push(MessageAction::ToggleReaction {
                                                    message_id: msg.id.clone(),
                                                    emoji: (*emoji).to_owned(),
                                                });
                                            }
                                        }
                                    });
                                });
                        }
                    });
                })
                .response
        },
    )
    .inner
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
                    render_markdown(ui, &pending.body, &pending.mentions, color);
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
