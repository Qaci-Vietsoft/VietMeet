//! Hoạt động view (M5): the feed of mentions, replies, reactions and missed calls with filter
//! chips, unread state, "mark all read" and open-the-source on click.
use eframe::egui::{
    self, Align, Align2, Frame, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use vietmeet_client::v1::{ActivityFilter, ActivityItem, ActivityKind};

use crate::activity::{self, FILTERS};
use crate::app::{App, AppTab, ConversationTab};
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::sync::ChatStore;
use crate::theme::{Tokens, ds};
use crate::widgets::{elided, initials, secondary_button};

const ROW_HEIGHT: f32 = 76.0;
const MAX_WIDTH: f32 = 760.0;

impl App {
    pub(crate) fn activity_pane(&mut self, ui: &mut Ui, store: Option<&ChatStore>) {
        let t = Tokens::of(ui);
        let Some(store) = store else { return };
        let state = &store.activity;
        let mut picked: Option<ActivityItem> = None;
        let mut mark_all = false;
        let mut load_more = false;
        let mut filter = self.activity_filter;

        Frame::new()
            .inner_margin(Margin::same(ds::PAD_COMPACT as i8))
            .show(ui, |ui| {
                ui.set_max_width(MAX_WIDTH);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Hoạt động")
                            .font(font_bold(ds::TEXT_H2))
                            .color(t.heading),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if state.unread > 0 {
                            if secondary_button(ui, "Đánh dấu tất cả đã đọc", 220.0).clicked()
                            {
                                mark_all = true;
                            }
                            ui.label(
                                RichText::new(format!("{} chưa đọc", state.unread))
                                    .font(font_regular(ds::TEXT_SMALL))
                                    .color(t.muted_fg),
                            );
                        }
                    });
                });
                ui.add_space(ds::GAP_COMPACT);
                ui.horizontal_wrapped(|ui| {
                    for (f, label) in FILTERS {
                        if filter_chip(ui, label, filter == f).clicked() {
                            filter = f;
                        }
                    }
                });
                ui.add_space(ds::GAP_COMPACT);
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("activity_scroll")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if !state.loaded {
                            let text = if state.failed {
                                "Không tải được hoạt động. Hãy thử lại sau."
                            } else {
                                "Đang tải…"
                            };
                            ui.add_space(ds::GAP);
                            ui.label(RichText::new(text).color(t.muted_fg));
                            return;
                        }
                        let mut shown = 0;
                        for item in state.visible(filter) {
                            shown += 1;
                            let chat = item
                                .conversation_id
                                .as_ref()
                                .and_then(|id| store.conversations.get(id))
                                .map(|c| c.display_title(&store.me.id));
                            if activity_row(ui, item, chat.as_deref()).clicked() {
                                picked = Some(item.clone());
                            }
                            ui.add_space(2.0);
                        }
                        if shown == 0 {
                            ui.add_space(ds::GAP);
                            ui.label(RichText::new(empty_text(filter)).color(t.muted_fg));
                        }
                        if state.has_more {
                            ui.add_space(ds::GAP_COMPACT);
                            let label = if state.loading_more {
                                "Đang tải…"
                            } else {
                                "Tải thêm"
                            };
                            if secondary_button(ui, label, 160.0).clicked() {
                                load_more = true;
                            }
                        }
                    });
            });

        self.activity_filter = filter;
        if let Some(sync) = &self.sync {
            if mark_all {
                sync.mark_all_activity_read();
            }
            if load_more {
                sync.load_more_activity();
            }
        }
        if let Some(item) = picked {
            self.open_activity_item(&item);
        }
    }

    /// Mark the item read and open its source message, highlighted.
    pub fn open_activity_item(&mut self, item: &ActivityItem) {
        if let Some(sync) = &self.sync {
            sync.mark_activity_read(&item.id);
        }
        if item.kind == ActivityKind::MissedCall {
            self.open_calls_tab();
            return;
        }
        let Some(conversation_id) = item.conversation_id.clone() else {
            return;
        };
        self.select_conversation(conversation_id);
        self.tab = AppTab::Chat;
        self.conv_tab = ConversationTab::Messages;
        if let Some(message_id) = &item.message_id {
            self.scroll_to_message = Some(message_id.clone());
            self.highlighted_message = Some((message_id.clone(), std::time::Instant::now()));
        }
    }
}

fn empty_text(filter: ActivityFilter) -> &'static str {
    match filter {
        ActivityFilter::All => "Chưa có hoạt động nào.",
        ActivityFilter::Unread => "Bạn đã đọc hết mọi hoạt động.",
        _ => "Không có hoạt động nào trong mục này.",
    }
}

fn filter_chip(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let t = Tokens::of(ui);
    let galley = elided(ui, label, font_medium(ds::TEXT_SMALL), t.fg, 200.0);
    let size = vec2(galley.size().x + 28.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, active, label));
    let (fill, fg) = if active {
        (t.info_bg, t.primary_strong)
    } else if response.hovered() {
        (t.muted_bg, t.fg)
    } else {
        (egui::Color32::TRANSPARENT, t.muted_fg)
    };
    ui.painter().rect_filled(rect, ds::RADIUS_PILL, fill);
    ui.painter().rect_stroke(
        rect,
        ds::RADIUS_PILL,
        Stroke::new(1.0, if active { t.primary_strong } else { t.border }),
        StrokeKind::Inside,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS_PILL,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }
    let galley = elided(ui, label, font_medium(ds::TEXT_SMALL), fg, 200.0);
    let pos = pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(pos, galley, fg);
    response
}

fn activity_row(ui: &mut Ui, item: &ActivityItem, chat: Option<&str>) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let headline = activity::headline(item);
    let label = if item.read {
        headline.clone()
    } else {
        format!("Chưa đọc: {headline}")
    };
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &label));
    let fill = if response.hovered() {
        t.muted_bg
    } else if !item.read {
        t.info_bg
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
    let center = pos2(rect.left() + 28.0, rect.center().y);
    ui.painter().circle_filled(center, 18.0, t.primary_strong);
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        initials(&item.actor.display_name),
        font_bold(13.0),
        t.on_primary,
    );

    let left = rect.left() + 58.0;
    let right_reserve = 92.0;
    let width = (rect.right() - left - right_reserve).max(60.0);
    let head_font = if item.read {
        font_medium(ds::TEXT_SMALL)
    } else {
        font_bold(ds::TEXT_SMALL)
    };
    let g = elided(ui, &headline, head_font, t.heading, width);
    ui.painter()
        .galley(pos2(left, rect.top() + 10.0), g, t.heading);
    let preview = if item.preview.is_empty() {
        "Tin nhắn không còn khả dụng".to_owned()
    } else {
        item.preview.lines().next().unwrap_or("").trim().to_owned()
    };
    let g = elided(ui, &preview, font_regular(ds::TEXT_BADGE), t.fg, width);
    ui.painter().galley(pos2(left, rect.top() + 32.0), g, t.fg);
    if let Some(chat) = chat {
        let g = elided(ui, chat, font_regular(ds::TEXT_BADGE), t.muted_fg, width);
        ui.painter()
            .galley(pos2(left, rect.top() + 52.0), g, t.muted_fg);
    }

    let time = activity::when(&item.created_at);
    let g = elided(ui, &time, font_regular(ds::TEXT_BADGE), t.muted_fg, 80.0);
    ui.painter().galley(
        pos2(rect.right() - 12.0 - g.size().x, rect.top() + 12.0),
        g,
        t.muted_fg,
    );
    if !item.read {
        ui.painter().circle_filled(
            pos2(rect.right() - 20.0, rect.top() + 46.0),
            5.0,
            t.primary_strong,
        );
    }
    response
}
