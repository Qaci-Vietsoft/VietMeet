//! Top-bar search result list (M4): groups "Tin nhắn" and "Mọi người", with a note when the
//! results come from this device only (offline or server unreachable).
use eframe::egui::{
    self, Align2, Area, Frame, Margin, Order, Rect, RichText, Sense, Stroke, Ui, WidgetInfo, pos2,
    vec2,
};
use vietmeet_client::v1::{Message, User};

use crate::app::App;
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::markdown::plain_mentions;
use crate::search::Source;
use crate::sync::ChatStore;
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, banner, elided, initials};

const PANEL_MAX_WIDTH: f32 = 440.0;
const ROW_HEIGHT: f32 = 56.0;

/// What the user picked in the list.
enum Pick {
    Message(Box<Message>),
    Person(User),
}

impl App {
    pub(crate) fn search_results_panel(&mut self, ui: &mut Ui, store: Option<&ChatStore>) {
        if !self.search.open {
            return;
        }
        let t = Tokens::of(ui);
        let anchor = self.search_rect.unwrap_or_else(|| {
            Rect::from_min_size(pos2(ui.max_rect().right() - 380.0, 56.0), vec2(380.0, 44.0))
        });
        let width = anchor.width().clamp(280.0, PANEL_MAX_WIDTH);
        let pos = pos2((anchor.right() - width).max(8.0), anchor.bottom() + 6.0);
        let max_height = (ui.ctx().content_rect().bottom() - pos.y - 16.0).max(160.0);

        let mut pick: Option<Pick> = None;
        let mut close = false;
        let area = Area::new(egui::Id::unique("shell_search_results"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(width - 20.0);
                        egui::ScrollArea::vertical()
                            .max_height(max_height - 20.0)
                            // The area keeps its "searching" size; without this the results stay clipped to it.
                            .min_scrolled_height(max_height - 20.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                pick = self.search_results_body(ui, store);
                            });
                    });
            });
        // Escape or a click outside the list and the box closes it.
        let clicked_elsewhere = ui.input(|i| i.pointer.any_click())
            && ui
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || clicked_elsewhere {
            close = true;
        }

        match pick {
            Some(Pick::Message(m)) => self.open_message_hit(&m),
            Some(Pick::Person(u)) => self.open_person_hit(u),
            None if close => self.close_search(),
            None => {}
        }
    }

    fn search_results_body(&self, ui: &mut Ui, store: Option<&ChatStore>) -> Option<Pick> {
        let t = Tokens::of(ui);
        let s = &self.search;
        let mut pick = None;
        if s.source == Source::Device && !s.loading {
            banner(ui, Tone::Info, "Kết quả chỉ từ thiết bị này.");
            ui.add_space(6.0);
        }
        if s.loading && s.messages.is_empty() && s.people.is_empty() {
            ui.label(
                RichText::new("Đang tìm…")
                    .font(font_regular(ds::TEXT_SMALL))
                    .color(t.muted_fg),
            );
            return None;
        }
        if s.messages.is_empty() && s.people.is_empty() {
            ui.label(
                RichText::new(format!("Không tìm thấy kết quả cho “{}”.", s.searched))
                    .font(font_regular(ds::TEXT_SMALL))
                    .color(t.muted_fg),
            );
            return None;
        }
        if !s.messages.is_empty() {
            group_header(ui, "Tin nhắn");
            for m in &s.messages {
                let title = store
                    .and_then(|st| st.conversations.get(&m.conversation_id))
                    .map(|c| c.display_title(store.map_or("", |st| st.me.id.as_str())))
                    .unwrap_or_else(|| "Cuộc trò chuyện".to_owned());
                let preview = format!(
                    "{}: {}",
                    m.author.display_name,
                    plain_mentions(&one_line(&m.body))
                );
                if result_row(ui, &title, &preview, &format!("{title}, {preview}")).clicked() {
                    pick = Some(Pick::Message(Box::new(m.clone())));
                }
            }
        }
        if !s.people.is_empty() {
            ui.add_space(6.0);
            group_header(ui, "Mọi người");
            for u in &s.people {
                if result_row(ui, &u.display_name, &u.email, &u.display_name).clicked() {
                    pick = Some(Pick::Person(u.clone()));
                }
            }
        }
        pick
    }
}

fn group_header(ui: &mut Ui, text: &str) {
    let t = Tokens::of(ui);
    ui.label(
        RichText::new(text)
            .font(font_bold(ds::TEXT_BADGE))
            .color(t.muted_fg),
    );
}

/// First non-empty line, so Markdown blocks stay on one row.
fn one_line(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_owned()
}

fn result_row(ui: &mut Ui, title: &str, subtitle: &str, label: &str) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, ds::RADIUS_SM, t.muted_bg);
    }
    let center = pos2(rect.left() + 22.0, rect.center().y);
    ui.painter().circle_filled(center, 16.0, t.primary_strong);
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        initials(title),
        font_bold(12.0),
        t.on_primary,
    );
    let left = rect.left() + 48.0;
    let width = (rect.right() - left - 8.0).max(40.0);
    let g = elided(ui, title, font_medium(ds::TEXT_SMALL), t.heading, width);
    ui.painter()
        .galley(pos2(left, rect.top() + 9.0), g, t.heading);
    let g = elided(
        ui,
        subtitle,
        font_regular(ds::TEXT_BADGE),
        t.muted_fg,
        width,
    );
    ui.painter()
        .galley(pos2(left, rect.top() + 30.0), g, t.muted_fg);
    response
}
