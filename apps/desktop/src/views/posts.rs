//! Channel tabs (M7): Bài đăng (posts, replies, announcements, lock), Ghi chú (note with
//! preview and local versions) and pinned link tabs.
use std::future::Future;
use std::sync::Arc;

use eframe::egui::{self, Align, Frame, Layout, Margin, RichText, Stroke, Ui, vec2};

use crate::activity;
use crate::app::App;
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::markdown::render_markdown;
use crate::posts::{
    self, ChannelTab, Note, Post, PostMsg, PostsApi, PostsError, REPLIES_LOCKED, validate_link_url,
};
use crate::teams::TeamRole;
use crate::theme::{Tokens, ds};
use crate::views::shell::empty_state;
use crate::widgets::{
    Tone, banner, icon_button, initials, primary_button, secondary_button, text_field,
};

/// What a channel change was, so its error lands next to the control that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelOp {
    Reload,
    NewPost,
    Reply(String),
    Lock,
    SaveNote,
    AddLink,
    DeleteLink,
}

enum PostAction {
    NewPost,
    Reply(String),
    ToggleThread(String),
    Quote(String, String),
    ClearQuote(String),
    Lock(String, bool),
}

impl App {
    /// Reload the open channel's posts, note and links.
    pub fn reload_channel(&mut self) {
        let Some(channel) = self.posts.channel.clone() else {
            return;
        };
        self.channel_mutate(channel, ChannelOp::Reload, |_, _, _| async { Ok(()) });
    }

    /// Run a change on `channel`, then reload it.
    pub fn channel_mutate<Fut>(
        &mut self,
        channel: String,
        op: ChannelOp,
        run: impl FnOnce(Arc<dyn PostsApi>, String, String) -> Fut + Send + 'static,
    ) where
        Fut: Future<Output = Result<(), PostsError>> + Send + 'static,
    {
        let Some(auth) = &self.auth else { return };
        self.posts.loading = true;
        if op != ChannelOp::Reload {
            self.posts.busy = true;
        }
        let api = self.posts_api.clone();
        let token = auth.token.clone();
        let expanded = self.posts.expanded.clone();
        self.spawn(async move {
            let result = run(api.clone(), token.clone(), channel.clone()).await;
            let data = posts::load_channel(&*api, &token, &channel, &expanded).await;
            crate::app::Msg::ChannelDone(channel, op, result.err(), data)
        });
    }

    pub(crate) fn apply_channel_done(
        &mut self,
        channel: String,
        op: ChannelOp,
        op_error: Option<PostsError>,
        data: Result<posts::ChannelSnapshot, vietmeet_client::ApiError>,
    ) {
        if self.posts.channel.as_deref() != Some(channel.as_str()) {
            return;
        }
        self.posts.busy = false;
        self.posts.loading = false;
        self.posts.last_load = Some(std::time::Instant::now());
        match data {
            Ok(snapshot) => self.posts.apply(snapshot),
            Err(e) => {
                self.posts.loaded = true;
                self.posts.error = Some(posts::error_text(&e));
            }
        }
        let text = |e: &vietmeet_client::ApiError| posts::error_text(e);
        match (op, op_error) {
            (ChannelOp::NewPost, None) => {
                self.posts.new_post.clear();
                self.posts.headline.clear();
                self.posts.announce = false;
                self.posts.post_error = None;
            }
            (ChannelOp::NewPost, Some(PostsError::Api(e))) => {
                self.posts.post_error = Some(text(&e));
            }
            (ChannelOp::Reply(id), None) => {
                self.posts.replies.remove(&id);
            }
            (ChannelOp::Reply(id), Some(PostsError::Api(e))) => {
                let draft = self.posts.replies.entry(id).or_default();
                draft.error = Some(if e.code == REPLIES_LOCKED {
                    "Chỉ chủ nhóm được trả lời bài đăng này."
                } else {
                    text(&e)
                });
            }
            (ChannelOp::SaveNote, None) => {
                self.posts.note_editing = false;
                self.posts.note_preview = false;
                self.posts.note_conflict = None;
                self.posts.note_error = None;
                if let Some(note) = &self.posts.note {
                    self.posts.note_draft = note.body.clone();
                    self.posts.note_base = note.version;
                    self.keep_note_version(&channel, note.clone());
                }
            }
            (ChannelOp::SaveNote, Some(PostsError::Conflict(current))) => {
                self.keep_note_version(&channel, current.clone());
                self.posts.note_conflict = Some(current);
                self.posts.note_error = Some("Ghi chú đã được người khác cập nhật.");
            }
            (ChannelOp::SaveNote, Some(PostsError::Api(e))) => {
                self.posts.note_error = Some(text(&e));
            }
            (ChannelOp::AddLink, None) => {
                self.posts.link_dialog = false;
                self.posts.link_title.clear();
                self.posts.link_url.clear();
                self.posts.link_error = None;
            }
            (ChannelOp::AddLink, Some(PostsError::Api(e))) => {
                self.posts.link_error =
                    Some(if e.code == vietmeet_client::v1::codes::INVALID_REQUEST {
                        "Chỉ ghim được liên kết bắt đầu bằng https://."
                    } else {
                        text(&e)
                    });
            }
            (_, Some(PostsError::Api(e))) => self.posts.error = Some(text(&e)),
            _ => {}
        }
    }

    /// Keep a note version on this device (once per version).
    fn keep_note_version(&self, channel: &str, note: Note) {
        if note.version == 0 {
            return;
        }
        if let Some(ls) = &self.local_store {
            ls.record_note_version(
                channel,
                note.version,
                &note.body,
                note.updated_at.as_deref().unwrap_or(""),
            );
        }
    }

    /// Tab strip plus the body of the selected tab.
    pub(crate) fn channel_body(&mut self, ui: &mut Ui, channel_id: &str, role: Option<TeamRole>) {
        self.posts.open(channel_id);
        if self.posts.needs_load() {
            self.reload_channel();
        }
        ui.ctx().request_repaint_after(posts::REFRESH_EVERY);
        self.channel_tabs(ui);
        // Posts are the channel's messages: showing them reads them.
        if self.posts.tab == ChannelTab::Posts
            && let Some(sync) = &self.sync
        {
            sync.mark_read_if_unread(channel_id);
        }
        match self.posts.tab.clone() {
            ChannelTab::Posts => self.posts_tab(ui, channel_id, role),
            ChannelTab::Notes => self.notes_tab(ui, channel_id),
            ChannelTab::Files => {
                self.attach_dialog(ui);
                self.files_tab(ui, channel_id, None);
            }
            ChannelTab::Link(id) => self.link_tab(ui, channel_id, &id),
        }
        self.link_dialog_window(ui, channel_id);
    }

    fn channel_tabs(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let mut select: Option<ChannelTab> = None;
        let mut add_link = false;
        egui::Panel::top("channel_tabs")
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(16, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut tab = |ui: &mut Ui, label: &str, target: ChannelTab| {
                        let active = self.posts.tab == target;
                        let text = RichText::new(label)
                            .font(if active {
                                font_bold(ds::TEXT_SMALL)
                            } else {
                                font_medium(ds::TEXT_SMALL)
                            })
                            .color(if active { t.primary_strong } else { t.muted_fg });
                        if ui.selectable_label(active, text).clicked() {
                            select = Some(target);
                        }
                    };
                    tab(ui, "Bài đăng", ChannelTab::Posts);
                    tab(ui, "Ghi chú", ChannelTab::Notes);
                    tab(ui, "Tệp", ChannelTab::Files);
                    for link in &self.posts.links {
                        tab(ui, &link.title, ChannelTab::Link(link.id.clone()));
                    }
                    if icon_button(ui, Icon::Plus, "Ghim liên kết").clicked() {
                        add_link = true;
                    }
                });
            });
        if let Some(tab) = select {
            self.posts.tab = tab;
        }
        if add_link {
            self.posts.link_dialog = true;
            self.posts.link_error = None;
        }
    }

    fn posts_tab(&mut self, ui: &mut Ui, channel_id: &str, role: Option<TeamRole>) {
        let t = Tokens::of(ui);
        let me = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();
        let is_owner = role == Some(TeamRole::Owner);
        let mut actions: Vec<PostAction> = Vec::new();

        egui::Panel::bottom("post_composer")
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                if let Some(error) = self.posts.post_error {
                    banner(ui, Tone::Error, error);
                    ui.add_space(6.0);
                }
                ui.checkbox(&mut self.posts.announce, "Đăng dưới dạng thông báo");
                if self.posts.announce {
                    let width = ui.available_width().min(480.0);
                    text_field(
                        ui,
                        "Tiêu đề thông báo",
                        &mut self.posts.headline,
                        "Ví dụ: Nghỉ Tết",
                        width,
                    );
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 120.0).max(80.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.posts.new_post)
                            .hint_text(RichText::new("Bắt đầu bài đăng mới…").color(t.muted_fg))
                            .desired_rows(2)
                            .desired_width(width)
                            .margin(Margin::symmetric(12, 11)),
                    );
                    let ready = !self.posts.new_post.trim().is_empty() && !self.posts.busy;
                    ui.add_enabled_ui(ready, |ui| {
                        if primary_button(ui, "Đăng", 100.0).clicked() {
                            actions.push(PostAction::NewPost);
                        }
                    });
                });
            });

        egui::ScrollArea::vertical()
            .id_salt("posts_scroll")
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.add_space(8.0);
                if let Some(error) = self.posts.error {
                    banner(ui, Tone::Error, error);
                    ui.add_space(6.0);
                }
                if self.posts.posts.is_empty() {
                    if self.posts.loaded {
                        empty_state(
                            ui,
                            Icon::Chat,
                            "Chưa có bài đăng",
                            "Hãy bắt đầu bài đăng đầu tiên của kênh.",
                        );
                    } else {
                        ui.label(RichText::new("Đang tải…").color(t.muted_fg));
                    }
                    return;
                }
                let posts = self.posts.posts.clone();
                for post in &posts {
                    ui.push_id(&post.root.id, |ui| {
                        self.post_card(ui, post, &me, is_owner, &mut actions);
                    });
                    ui.add_space(8.0);
                }
            });

        for action in actions {
            self.run_post_action(channel_id, action);
        }
    }

    fn run_post_action(&mut self, channel_id: &str, action: PostAction) {
        let channel = channel_id.to_owned();
        match action {
            PostAction::NewPost => {
                let body = self.posts.new_post.trim().to_owned();
                let headline = self
                    .posts
                    .announce
                    .then(|| self.posts.headline.trim().to_owned());
                if headline.as_deref() == Some("") {
                    self.posts.post_error = Some("Hãy nhập tiêu đề cho thông báo.");
                    return;
                }
                self.posts.post_error = None;
                self.channel_mutate(
                    channel,
                    ChannelOp::NewPost,
                    move |api, token, ch| async move {
                        api.create_post(&token, &ch, &body, headline.as_deref())
                            .await
                            .map(|_| ())
                            .map_err(PostsError::from)
                    },
                );
            }
            PostAction::Reply(post_id) => {
                let draft = self
                    .posts
                    .replies
                    .get(&post_id)
                    .cloned()
                    .unwrap_or_default();
                if draft.text.trim().is_empty() {
                    return;
                }
                self.posts.expanded.insert(post_id.clone());
                let id = post_id.clone();
                self.channel_mutate(
                    channel,
                    ChannelOp::Reply(post_id),
                    move |api, token, ch| async move {
                        api.reply(&token, &ch, &id, &draft.text, draft.quote.as_deref())
                            .await
                            .map(|_| ())
                            .map_err(PostsError::from)
                    },
                );
            }
            PostAction::ToggleThread(post_id) => {
                if !self.posts.expanded.remove(&post_id) {
                    self.posts.expanded.insert(post_id);
                }
                self.reload_channel();
            }
            PostAction::Quote(post_id, reply_id) => {
                self.posts.replies.entry(post_id).or_default().quote = Some(reply_id);
            }
            PostAction::ClearQuote(post_id) => {
                self.posts.replies.entry(post_id).or_default().quote = None;
            }
            PostAction::Lock(post_id, locked) => {
                self.channel_mutate(channel, ChannelOp::Lock, move |api, token, ch| async move {
                    api.set_replies_locked(&token, &ch, &post_id, locked)
                        .await
                        .map_err(PostsError::from)
                });
            }
        }
    }

    fn post_card(
        &mut self,
        ui: &mut Ui,
        post: &Post,
        me: &str,
        is_owner: bool,
        actions: &mut Vec<PostAction>,
    ) {
        let t = Tokens::of(ui);
        let id = post.root.id.clone();
        let expanded = self.posts.expanded.contains(&id);
        let replies: Vec<PostMsg> = if expanded {
            self.posts
                .threads
                .get(&id)
                .cloned()
                .unwrap_or_else(|| post.last_replies.clone())
        } else {
            post.last_replies.clone()
        };
        let locked = post.root.replies_locked;
        let can_lock = post.root.author.id == me || is_owner;
        let can_reply = !locked || is_owner;
        Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(ds::RADIUS)
            .inner_margin(Margin::same(14))
            .outer_margin(Margin::symmetric(16, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(headline) = &post.root.headline {
                    Frame::new()
                        .fill(t.wait_bg)
                        .corner_radius(ds::RADIUS_SM)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(format!("📢 {headline}"))
                                    .font(font_bold(ds::TEXT_LABEL))
                                    .color(t.wait_fg),
                            );
                        });
                    ui.add_space(8.0);
                }
                message_header(ui, &post.root, me);
                ui.add_space(4.0);
                render_markdown(ui, &post.root.body, &[], t.fg);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if locked {
                        ui.label(
                            RichText::new("Chỉ chủ nhóm được trả lời")
                                .font(font_regular(ds::TEXT_BADGE))
                                .color(t.wait_fg),
                        );
                    }
                    if can_lock {
                        let label = if locked {
                            "Mở khóa trả lời"
                        } else {
                            "Khóa trả lời"
                        };
                        if ui.small_button(label).clicked() {
                            actions.push(PostAction::Lock(id.clone(), !locked));
                        }
                    }
                });
                if post.reply_count > 0 {
                    ui.add_space(6.0);
                    ui.separator();
                    let hidden = post.reply_count.saturating_sub(replies.len());
                    if !expanded && hidden > 0 {
                        let label = format!("Xem thêm {hidden} trả lời");
                        if ui
                            .link(RichText::new(label).color(t.primary_strong))
                            .clicked()
                        {
                            actions.push(PostAction::ToggleThread(id.clone()));
                        }
                    } else if expanded
                        && post.reply_count > 2
                        && ui
                            .link(RichText::new("Thu gọn").color(t.primary_strong))
                            .clicked()
                    {
                        actions.push(PostAction::ToggleThread(id.clone()));
                    }
                    for reply in &replies {
                        ui.add_space(6.0);
                        ui.push_id(&reply.id, |ui| {
                            ui.indent("reply", |ui| {
                                message_header(ui, reply, me);
                                if let Some((author, excerpt)) = &reply.quote {
                                    Frame::new()
                                        .fill(t.muted_bg)
                                        .corner_radius(ds::RADIUS_SM)
                                        .inner_margin(Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!("{author}: {excerpt}"))
                                                    .font(font_regular(ds::TEXT_BADGE))
                                                    .color(t.muted_fg),
                                            );
                                        });
                                }
                                render_markdown(ui, &reply.body, &[], t.fg);
                                if can_reply
                                    && ui
                                        .small_button("Trả lời")
                                        .on_hover_text("Trả lời và trích dẫn")
                                        .clicked()
                                {
                                    actions.push(PostAction::Quote(id.clone(), reply.id.clone()));
                                }
                            });
                        });
                    }
                }
                ui.add_space(8.0);
                if !can_reply {
                    ui.label(
                        RichText::new("Chỉ chủ nhóm được trả lời bài đăng này.")
                            .font(font_regular(ds::TEXT_SMALL))
                            .color(t.muted_fg),
                    );
                    return;
                }
                self.reply_box(ui, post, &replies, actions);
            });
    }

    fn reply_box(
        &mut self,
        ui: &mut Ui,
        post: &Post,
        replies: &[PostMsg],
        actions: &mut Vec<PostAction>,
    ) {
        let t = Tokens::of(ui);
        let id = post.root.id.clone();
        let draft = self.posts.replies.entry(id.clone()).or_default();
        if let Some(error) = draft.error {
            banner(ui, Tone::Error, error);
            ui.add_space(4.0);
        }
        if let Some(quote) = &draft.quote {
            let who = replies.iter().find(|r| r.id == *quote);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Trả lời {}",
                        who.map_or("", |r| r.author.display_name.as_str())
                    ))
                    .font(font_regular(ds::TEXT_BADGE))
                    .color(t.muted_fg),
                );
                if icon_button(ui, Icon::Close, "Bỏ trích dẫn").clicked() {
                    actions.push(PostAction::ClearQuote(id.clone()));
                }
            });
        }
        let busy = self.posts.busy;
        let draft = self.posts.replies.entry(id.clone()).or_default();
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 100.0).max(80.0);
            ui.add(
                egui::TextEdit::multiline(&mut draft.text)
                    .hint_text(RichText::new("Trả lời…").color(t.muted_fg))
                    .desired_rows(1)
                    .desired_width(width)
                    .margin(Margin::symmetric(12, 11)),
            );
            ui.add_enabled_ui(!draft.text.trim().is_empty() && !busy, |ui| {
                if secondary_button(ui, "Gửi", 80.0).clicked() {
                    actions.push(PostAction::Reply(id.clone()));
                }
            });
        });
    }

    fn notes_tab(&mut self, ui: &mut Ui, channel_id: &str) {
        let t = Tokens::of(ui);
        let mut save = false;
        let mut start_edit = false;
        let mut cancel = false;
        let mut reload = false;
        let mut copy = false;
        egui::ScrollArea::vertical()
            .id_salt("notes_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some(error) = self.posts.error {
                            banner(ui, Tone::Error, error);
                            ui.add_space(6.0);
                        }
                        let (version, by) = self.posts.note.as_ref().map_or((0, None), |n| {
                            (n.version, n.updated_by.as_ref().map(|u| u.display_name.clone()))
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Ghi chú của kênh")
                                    .font(font_bold(ds::TEXT_H3))
                                    .color(t.heading),
                            );
                            if version > 0 {
                                let by = by.map(|b| format!(" · {b}")).unwrap_or_default();
                                ui.label(
                                    RichText::new(format!("Phiên bản {version}{by}"))
                                        .font(font_regular(ds::TEXT_BADGE))
                                        .color(t.muted_fg),
                                );
                            }
                        });
                        ui.add_space(8.0);
                        if let Some(error) = self.posts.note_error {
                            banner(ui, Tone::Error, error);
                            if self.posts.note_conflict.is_some() {
                                ui.horizontal(|ui| {
                                    if secondary_button(ui, "Tải lại bản mới", 160.0).clicked() {
                                        reload = true;
                                    }
                                    if secondary_button(ui, "Sao chép nội dung của tôi", 240.0)
                                        .clicked()
                                    {
                                        copy = true;
                                    }
                                });
                            }
                            ui.add_space(6.0);
                        } else if self.posts.note_outdated() {
                            banner(
                                ui,
                                Tone::Warn,
                                "Ghi chú đã có phiên bản mới hơn. Nếu lưu, bạn sẽ nhận thông báo xung đột.",
                            );
                            ui.add_space(6.0);
                        }
                        if self.posts.note_editing {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.posts.note_preview, false, "Soạn");
                                ui.selectable_value(&mut self.posts.note_preview, true, "Xem trước");
                            });
                            ui.add_space(6.0);
                            if self.posts.note_preview {
                                render_markdown(ui, &self.posts.note_draft, &[], t.fg);
                            } else {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.posts.note_draft)
                                        .hint_text(
                                            RichText::new("Viết ghi chú bằng Markdown…")
                                                .color(t.muted_fg),
                                        )
                                        .desired_rows(12)
                                        .desired_width(f32::INFINITY)
                                        .margin(Margin::symmetric(12, 11)),
                                );
                            }
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(!self.posts.busy, |ui| {
                                    if primary_button(ui, "Lưu", 100.0).clicked() {
                                        save = true;
                                    }
                                });
                                if secondary_button(ui, "Hủy", 100.0).clicked() {
                                    cancel = true;
                                }
                            });
                        } else {
                            let empty = self.posts.note.as_ref().is_none_or(|n| n.body.is_empty());
                            if empty {
                                ui.label(
                                    RichText::new("Kênh chưa có ghi chú.").color(t.muted_fg),
                                );
                            } else if let Some(note) = &self.posts.note {
                                render_markdown(ui, &note.body, &[], t.fg);
                            }
                            ui.add_space(8.0);
                            if secondary_button(ui, "Chỉnh sửa", 120.0).clicked() {
                                start_edit = true;
                            }
                        }
                        ui.add_space(12.0);
                        self.note_versions(ui, channel_id);
                    });
            });
        if copy {
            ui.ctx().copy_text(self.posts.note_draft.clone());
        }
        if reload {
            if let Some(note) = self.posts.note_conflict.take().or(self.posts.note.clone()) {
                self.posts.note_draft = note.body.clone();
                self.posts.note_base = note.version;
            }
            self.posts.note_error = None;
            self.posts.note_editing = false;
            self.reload_channel();
        }
        if cancel {
            self.posts.note_editing = false;
            self.posts.note_preview = false;
            self.posts.note_error = None;
            self.posts.note_conflict = None;
            if let Some(note) = &self.posts.note {
                self.posts.note_draft = note.body.clone();
                self.posts.note_base = note.version;
            }
        }
        if start_edit {
            if let Some(note) = &self.posts.note {
                self.posts.note_draft = note.body.clone();
                self.posts.note_base = note.version;
            }
            self.posts.note_editing = true;
            self.posts.note_preview = false;
            self.posts.note_error = None;
        }
        if save {
            let body = self.posts.note_draft.clone();
            let base = self.posts.note_base;
            // Keep the version being replaced before the save.
            if let Some(note) = self.posts.note.clone() {
                self.keep_note_version(channel_id, note);
            }
            self.posts.note_error = None;
            self.channel_mutate(
                channel_id.to_owned(),
                ChannelOp::SaveNote,
                move |api, token, ch| async move {
                    api.put_note(&token, &ch, &body, base).await.map(|_| ())
                },
            );
        }
    }

    fn note_versions(&mut self, ui: &mut Ui, channel_id: &str) {
        let t = Tokens::of(ui);
        let versions = self
            .local_store
            .as_ref()
            .map(|ls| ls.list_note_versions(channel_id))
            .unwrap_or_default();
        let current = self.posts.note.as_ref().map_or(0, |n| n.version);
        let older: Vec<_> = versions.into_iter().filter(|v| v.0 < current).collect();
        if older.is_empty() {
            return;
        }
        let label = format!("Phiên bản trước trên máy này ({})", older.len());
        egui::CollapsingHeader::new(RichText::new(label).font(font_medium(ds::TEXT_SMALL)))
            .id_salt("note_versions")
            .default_open(self.posts.show_versions)
            .show(ui, |ui| {
                for (version, body, at) in &older {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Phiên bản {version} · {}", activity::when(at)))
                            .font(font_regular(ds::TEXT_BADGE))
                            .color(t.muted_fg),
                    );
                    Frame::new()
                        .fill(t.muted_bg)
                        .corner_radius(ds::RADIUS_SM)
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            render_markdown(ui, body, &[], t.fg);
                        });
                    if ui.small_button("Dùng bản này để soạn").clicked() {
                        self.posts.note_draft = body.clone();
                        self.posts.note_editing = true;
                        self.posts.note_preview = false;
                    }
                }
            });
    }

    fn link_tab(&mut self, ui: &mut Ui, channel_id: &str, link_id: &str) {
        let t = Tokens::of(ui);
        let Some(link) = self.posts.links.iter().find(|l| l.id == link_id).cloned() else {
            return;
        };
        let mut delete = false;
        Frame::new()
            .inner_margin(Margin::symmetric(16, 16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(&link.title)
                        .font(font_bold(ds::TEXT_H3))
                        .color(t.heading),
                );
                ui.label(RichText::new(&link.url).color(t.muted_fg));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, "Mở trong trình duyệt", 220.0).clicked()
                        && let Some(url) = validate_link_url(&link.url)
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                    if secondary_button(ui, "Bỏ ghim", 120.0).clicked() {
                        delete = true;
                    }
                });
            });
        if delete {
            let id = link.id.clone();
            self.channel_mutate(
                channel_id.to_owned(),
                ChannelOp::DeleteLink,
                move |api, token, ch| async move {
                    api.delete_link(&token, &ch, &id)
                        .await
                        .map_err(PostsError::from)
                },
            );
        }
    }

    fn link_dialog_window(&mut self, ui: &mut Ui, channel_id: &str) {
        if !self.posts.link_dialog {
            return;
        }
        let t = Tokens::of(ui);
        let mut close = false;
        let mut submit = false;
        egui::Window::new("Ghim liên kết")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_LG)
                    .inner_margin(Margin::same(ds::PAD_COMPACT as i8)),
            )
            .show(ui.ctx(), |ui| {
                ui.set_width(420.0);
                ui.label(
                    RichText::new("Ghim liên kết")
                        .font(font_bold(ds::TEXT_H3))
                        .color(t.heading),
                );
                ui.add_space(8.0);
                if let Some(error) = self.posts.link_error {
                    banner(ui, Tone::Error, error);
                    ui.add_space(6.0);
                }
                text_field(ui, "Tên tab", &mut self.posts.link_title, "Báo cáo", 420.0);
                ui.add_space(6.0);
                text_field(
                    ui,
                    "Địa chỉ (https://)",
                    &mut self.posts.link_url,
                    "https://example.vn/bao-cao",
                    420.0,
                );
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!self.posts.busy, |ui| {
                        if primary_button(ui, "Ghim", 100.0).clicked() {
                            submit = true;
                        }
                    });
                    if secondary_button(ui, "Hủy", 100.0).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.posts.link_dialog = false;
        }
        if submit {
            let title = self.posts.link_title.trim().to_owned();
            if title.is_empty() {
                self.posts.link_error = Some("Hãy nhập tên cho tab.");
            } else if let Some(url) = validate_link_url(&self.posts.link_url) {
                self.posts.link_error = None;
                self.channel_mutate(
                    channel_id.to_owned(),
                    ChannelOp::AddLink,
                    move |api, token, ch| async move {
                        api.add_link(&token, &ch, &title, &url)
                            .await
                            .map(|_| ())
                            .map_err(PostsError::from)
                    },
                );
            } else {
                self.posts.link_error = Some("Chỉ ghim được liên kết bắt đầu bằng https://.");
            }
        }
    }
}

fn message_header(ui: &mut Ui, msg: &PostMsg, me: &str) {
    let t = Tokens::of(ui);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 14.0, t.primary_strong);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initials(&msg.author.display_name),
            font_bold(11.0),
            t.on_primary,
        );
        let name = if msg.author.id == me {
            "Bạn"
        } else {
            msg.author.display_name.as_str()
        };
        ui.label(
            RichText::new(name)
                .font(font_bold(ds::TEXT_SMALL))
                .color(t.heading),
        );
        ui.label(
            RichText::new(activity::when(&msg.created_at))
                .font(font_regular(ds::TEXT_BADGE))
                .color(t.muted_fg),
        );
    });
}
