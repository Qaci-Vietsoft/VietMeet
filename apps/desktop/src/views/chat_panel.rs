//! Side panel: committed messages, pending sends and the IME-aware composer.
use eframe::egui::{self, Key, KeyboardShortcut, Margin, Modifiers, RichText, Ui, vec2};

use crate::app::App;
use crate::chat::MAX_CHARS;
use crate::fonts::{font_bold, font_medium};
use crate::icons::Icon;
use crate::theme::{Tokens, ds};
use crate::widgets::icon_button;

impl App {
    /// The meeting's conversation (M8), once sync has it.
    pub(crate) fn meeting_conversation(&self) -> Option<String> {
        let id = &self.meeting.as_ref()?.conversation_id;
        let store = self.sync.as_ref()?.snapshot();
        store.conversations.contains_key(id).then(|| id.clone())
    }

    /// Meeting chat on the meeting's conversation: same messages as the Chat tab, so the
    /// history stays after the meeting.
    fn meeting_conversation_panel(&mut self, ui: &mut Ui, conv_id: &str) {
        let t = Tokens::of(ui);
        let Some(store) = self.sync.as_ref().map(|s| s.snapshot()) else {
            return;
        };
        let Some(conv) = store.conversations.get(conv_id) else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Trò chuyện")
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Đóng trò chuyện").clicked() {
                    self.show_chat = false;
                }
            });
        });
        ui.separator();
        if let Some(sync) = &self.sync {
            sync.mark_read_if_unread(conv_id);
        }
        egui::Panel::bottom("meeting_conv_composer")
            .frame(egui::Frame::new().inner_margin(Margin {
                top: 8,
                ..Margin::ZERO
            }))
            .show_separator_line(false)
            .show(ui, |ui| {
                if ime_composer(
                    ui,
                    "meeting_conv_scroll",
                    &mut self.draft,
                    &mut self.ime,
                    false,
                ) && let Some(sync) = &self.sync
                {
                    sync.send(conv_id, &self.draft);
                    self.draft.clear();
                }
            });
        egui::ScrollArea::vertical()
            .id_salt("meeting_conv_messages")
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let mut previous: Option<&str> = None;
                let mut any = false;
                for message in conv.messages.iter().filter(|m| !m.deleted) {
                    any = true;
                    let mine = message.author.id == store.me.id;
                    if previous != Some(message.author.id.as_str()) {
                        ui.add_space(4.0);
                        let name = if mine {
                            "Bạn"
                        } else {
                            message.author.display_name.as_str()
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(name)
                                    .font(font_medium(ds::TEXT_BADGE))
                                    .color(t.muted_fg),
                            )
                            .truncate(),
                        );
                    }
                    previous = Some(message.author.id.as_str());
                    bubble(ui, &message.body, mine, false);
                }
                for pending in &conv.pending {
                    any = true;
                    bubble(ui, &pending.body, true, true);
                }
                if !any {
                    ui.label(RichText::new("Chưa có tin nhắn.").color(t.muted_fg));
                }
            });
    }

    pub(crate) fn chat_panel(&mut self, ui: &mut Ui) {
        if let Some(conv_id) = self.meeting_conversation() {
            self.meeting_conversation_panel(ui, &conv_id);
            return;
        }
        let t = Tokens::of(ui);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Trò chuyện")
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Đóng trò chuyện").clicked() {
                    self.show_chat = false;
                }
            });
        });
        ui.separator();
        ui.label(RichText::new("Đang tải cuộc trò chuyện…").color(t.muted_fg));
    }
}

/// Shared IME-safe multiline composer (Enter sends, Shift+Enter inserts newline).
/// Returns `true` when a non-empty message should be submitted.
pub(crate) fn ime_composer(
    ui: &mut Ui,
    id_salt: &str,
    draft: &mut String,
    ime: &mut crate::chat::ImeGuard,
    focus_end: bool,
) -> bool {
    let t = Tokens::of(ui);
    // Read the IME state before the text field consumes this frame's events.
    let may_send = ui.input(|i| ime.may_send(&i.events));
    let enter = ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.is_none());
    let mut submit = false;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - ds::TAP_TARGET - 8.0).max(80.0);
        let response = egui::ScrollArea::vertical()
            .id_salt(id_salt)
            .max_height(120.0)
            .max_width(width)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(draft)
                        // Fixed, so a popup drawn above the field does not move focus off it.
                        .id(egui::Id::unique((id_salt, "text")))
                        .hint_text(RichText::new("Nhắn tin…").color(t.muted_fg))
                        .desired_rows(1)
                        .desired_width((width - 24.0).max(40.0))
                        .char_limit(MAX_CHARS)
                        .margin(Margin::symmetric(12, 11))
                        .min_size(vec2(width, ds::TAP_TARGET))
                        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
                )
            })
            .inner;
        // Text was added from outside the field: keep typing after it.
        if focus_end {
            response.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
            let end = egui::text::CCursor::new(draft.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            egui::TextEdit::store_state(ui.ctx(), response.id, state);
        }
        submit |= response.has_focus() && enter;
        ui.add_enabled_ui(!draft.trim().is_empty(), |ui| {
            if icon_button(ui, Icon::Send, "Gửi").clicked() {
                submit = true;
                response.request_focus();
            }
        });
    });
    submit && may_send && !draft.trim().is_empty()
}

fn bubble(ui: &mut Ui, text: &str, mine: bool, pending: bool) {
    let t = Tokens::of(ui);
    let (fill, color) = if mine {
        (t.info_bg, t.info_fg)
    } else {
        (t.muted_bg, t.heading)
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(ds::RADIUS)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            if pending {
                ui.label(RichText::new("Đang gửi…").small().color(t.muted_fg));
            }
        });
}
