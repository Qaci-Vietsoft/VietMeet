//! The room: tiles, shared screen, toolbar and share picker.
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::app::App;
use crate::chat::ChatView;
use crate::fonts::{font_bold, font_medium};
use crate::icons::{self, Icon};
use crate::media::{
    FrameSlot,
    screen::ShareTarget,
    session::{Command, Status, View},
};
use crate::room;
use crate::theme::{Tokens, ds};
use crate::widgets::{
    Tone, ToolStyle, banner, elided, icon_button, paint_contain, paint_cover, paint_initials,
    primary_button, secondary_button, tool_button, tool_size,
};

struct Tile {
    key: String,
    name: String,
    mic_on: bool,
    speaking: bool,
    video: Option<FrameSlot>,
}

const GAP: f32 = 12.0;
/// Below this stage width the people strip moves under the shared screen.
const NARROW_STAGE: f32 = 480.0;

/// Small windows get an icon-only toolbar.
fn compact(ctx: &egui::Context) -> bool {
    let size = ctx.content_rect().size();
    size.x < 720.0 || size.y < 540.0
}

/// Which optional header items fit in `space`. `widths` is ordered from most to
/// least important: once one does not fit, everything after it is hidden too.
fn fit<const N: usize>(mut space: f32, widths: [f32; N]) -> [bool; N] {
    widths.map(|width| {
        space -= width;
        space >= 0.0
    })
}

/// Columns and tile width giving the largest 16:9 tiles for `count` people.
pub(crate) fn grid(count: usize, width: f32, height: f32) -> (usize, f32) {
    (1..=count.max(1))
        .map(|columns| {
            let rows = count.max(1).div_ceil(columns);
            let by_width = (width - GAP * (columns - 1) as f32) / columns as f32;
            let by_height = (height - GAP * (rows - 1) as f32) / rows as f32 * 16.0 / 9.0;
            (columns, by_width.min(by_height).max(0.0))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("at least one column")
}

impl App {
    pub(crate) fn meeting_screen(&mut self, ui: &mut Ui) {
        let Some(view) = self.session.as_ref().map(|s| s.view()) else {
            self.leave();
            return;
        };
        let chat = self.chat.as_ref().map(|c| c.view()).unwrap_or_default();
        self.meeting_layout(ui, &view, &chat);
    }

    fn meeting_layout(&mut self, ui: &mut Ui, view: &View, chat: &ChatView) {
        let t = Tokens::of(ui);
        let compact = compact(ui.ctx());
        if self.show_chat {
            self.read_messages = chat.messages.len();
        }

        egui::Panel::top("meeting_header")
            .exact_size(ds::TOPBAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(t.card)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| self.header(ui, view, chat.online));
        egui::Panel::bottom("meeting_toolbar")
            .exact_size(tool_size(compact).y + 24.0)
            .frame(egui::Frame::new().fill(t.card).inner_margin(12))
            .show(ui, |ui| {
                let unread = chat.messages.len().saturating_sub(self.read_messages);
                self.toolbar(ui, view, unread, compact);
            });
        if self.show_chat || self.room.show_people {
            let width = (ui.ctx().content_rect().width() * 0.42).clamp(260.0, 340.0);
            egui::Panel::right("chat_panel")
                .exact_size(width)
                .resizable(false)
                .frame(egui::Frame::new().fill(t.card).inner_margin(12))
                .show(ui, |ui| {
                    if self.room.show_people {
                        self.people_panel(ui);
                    } else {
                        self.chat_panel(ui, chat);
                    }
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.bg).inner_margin(GAP))
            .show(ui, |ui| {
                if view.status == Status::Failed {
                    self.lost(ui);
                    return;
                }
                if let Some(notice) = &view.notice {
                    banner(ui, Tone::Warn, notice);
                }
                self.lobby_requests(ui);
                self.stage(ui, view);
            });
        self.share_picker(ui);
    }

    fn header(&mut self, ui: &mut Ui, view: &View, chat_online: bool) {
        let t = Tokens::of(ui);
        let text = |ui: &Ui, text: &str, font: egui::FontId| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
                .size()
                .x
        };
        let body = egui::TextStyle::Body.resolve(ui.style());
        let space = ui.spacing().item_spacing.x;
        let item = |width: f32| width + space;
        let pill_width =
            |ui: &Ui, label: &str| item(text(ui, label, font_medium(ds::TEXT_BADGE)) + 20.0);
        let code = elided(ui, &self.code, font_bold(ds::TEXT_LABEL), t.heading, 160.0);
        let count = format!("{} người", view.peers.len() + 1);
        // Logo, separator, room code, copy and theme buttons are always shown.
        let mut left = ui.available_width()
            - (item(32.0) + item(6.0) + item(code.size().x) + 2.0 * item(ds::TAP_TARGET));
        let mut status = if view.status == Status::Reconnecting {
            Some("Đang kết nối lại…")
        } else if !chat_online {
            Some("Đang kết nối lại trò chuyện…")
        } else {
            None
        };
        if let Some(label) = status {
            if pill_width(ui, label) > left {
                status = Some("Đang nối lại…");
            }
            left -= pill_width(ui, status.unwrap_or_default());
        }
        let synthetic = if self.config.synthetic {
            pill_width(ui, "Chế độ thử")
        } else {
            0.0
        };
        let [show_count, show_code_label, show_synthetic, show_brand] = fit(
            left,
            [
                item(text(ui, &count, body.clone())),
                item(text(ui, "Mã phòng", body)),
                synthetic,
                item(text(ui, "VietMeet", font_bold(ds::TEXT_H3))),
            ],
        );

        ui.horizontal_centered(|ui| {
            if show_brand {
                self.brand(ui);
            } else {
                let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                icons::paint_logo(ui.painter(), rect);
            }
            ui.separator();
            if show_code_label {
                ui.label("Mã phòng");
            }
            ui.add(egui::Label::new(code));
            let (label, text) = match &self.meeting {
                Some(m) => ("Sao chép liên kết", m.join_url.clone()),
                None => ("Sao chép mã phòng", self.code.clone()),
            };
            if icon_button(ui, Icon::Copy, label).clicked() {
                ui.ctx().copy_text(text);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.theme_toggle(ui);
                if show_count {
                    ui.label(count);
                }
                if let Some(label) = status {
                    pill(ui, t.wait_bg, t.wait_fg, label);
                }
                if self.config.synthetic && show_synthetic {
                    pill(ui, t.info_bg, t.info_fg, "Chế độ thử");
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, view: &View, unread: usize, compact: bool) {
        let connected = view.status != Status::Failed;
        let gap = if compact { 8.0 } else { GAP };
        // The people list needs a signed-in meeting on a server that has roles.
        let roomy = self.room.supported && self.auth.is_some();
        let buttons = if roomy { 6 } else { 5 };
        let width = buttons as f32 * tool_size(compact).x + (buttons - 1) as f32 * gap;
        let block = room::share_block(self.my_role()).or(view
            .share_denied
            .then_some("Bạn không có quyền chia sẻ màn hình"));
        let waiting = if self.my_role().is_some_and(room::Role::can_manage) {
            room::waiting(&self.room.participants).len()
        } else {
            0
        };
        let button = |ui: &mut Ui, icon, label, hint, style| {
            tool_button(ui, icon, label, hint, style, compact)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            ui.add_enabled_ui(connected && view.mic_available, |ui| {
                let (icon, hint, style) = if view.mic_on {
                    (Icon::Mic, "Tắt mic", ToolStyle::Normal)
                } else {
                    (Icon::MicOff, "Bật mic", ToolStyle::Off)
                };
                if button(ui, icon, "Mic", hint, style).clicked() {
                    self.settings.mic_off = view.mic_on;
                    self.command(Command::Mic(!view.mic_on));
                }
            });
            ui.add_enabled_ui(connected && view.camera_available, |ui| {
                let (icon, hint, style) = if view.cam_on {
                    (Icon::Camera, "Tắt camera", ToolStyle::Normal)
                } else {
                    (Icon::CameraOff, "Bật camera", ToolStyle::Off)
                };
                if button(ui, icon, "Camera", hint, style).clicked() {
                    self.settings.camera_off = view.cam_on;
                    self.command(Command::Camera(!view.cam_on));
                }
            });
            ui.add_enabled_ui(connected && (block.is_none() || view.sharing), |ui| {
                let (icon, hint, style) = if view.sharing {
                    (Icon::StopShare, "Dừng chia sẻ", ToolStyle::Active)
                } else {
                    (
                        Icon::Share,
                        block.unwrap_or("Chia sẻ màn hình hoặc cửa sổ"),
                        ToolStyle::Normal,
                    )
                };
                if button(ui, icon, "Chia sẻ", hint, style).clicked() {
                    self.share_clicked();
                }
            });
            if roomy {
                let style = if self.room.show_people {
                    ToolStyle::Active
                } else {
                    ToolStyle::Normal
                };
                let response = button(ui, Icon::Users, "Mọi người", "Mọi người", style);
                if waiting > 0 {
                    badge(ui, &response, waiting);
                }
                if response.clicked() {
                    if self.room.show_people {
                        self.room.show_people = false;
                    } else {
                        self.open_people();
                    }
                }
            }
            let style = if self.show_chat {
                ToolStyle::Active
            } else {
                ToolStyle::Normal
            };
            let response = button(ui, Icon::Chat, "Trò chuyện", "Trò chuyện", style);
            if unread > 0 {
                badge(ui, &response, unread);
            }
            if response.clicked() {
                self.show_chat = !self.show_chat;
                if self.show_chat {
                    self.room.show_people = false;
                }
                self.ime.reset();
            }
            if button(ui, Icon::Leave, "Rời phòng", "Rời phòng", ToolStyle::Danger).clicked()
            {
                self.leave();
            }
        });
    }

    fn command(&self, command: Command) {
        if let Some(session) = &self.session {
            session.send(command);
        }
    }

    fn lost(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            banner(ui, Tone::Error, "Mất kết nối cuộc họp.");
            if primary_button(ui, "Thử lại", 220.0).clicked() {
                self.rejoin();
            }
            if secondary_button(ui, "Rời phòng", 220.0).clicked() {
                self.leave();
            }
        });
    }

    fn tiles(&self, view: &View) -> Vec<Tile> {
        let mut tiles = vec![Tile {
            key: "self".into(),
            name: format!("{} (bạn)", self.settings.name.trim()),
            mic_on: view.mic_on,
            speaking: false,
            video: view.local_video.clone().filter(|_| view.cam_on),
        }];
        tiles.extend(view.peers.iter().map(|peer| Tile {
            key: peer.id.clone(),
            name: peer.name.clone(),
            mic_on: peer.mic_on,
            speaking: peer.speaking,
            video: peer.video.clone().filter(|_| peer.cam_on),
        }));
        tiles
    }

    fn stage(&mut self, ui: &mut Ui, view: &View) {
        let t = Tokens::of(ui);
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let tiles = self.tiles(view);

        let Some(share) = &view.share else {
            let (columns, width) = grid(tiles.len(), area.width(), area.height());
            let size = vec2(width, width * 9.0 / 16.0);
            let rows = tiles.len().div_ceil(columns);
            let top = area.center().y - (rows as f32 * (size.y + GAP) - GAP) / 2.0;
            for (row, chunk) in tiles.chunks(columns).enumerate() {
                let left = area.center().x - (chunk.len() as f32 * (size.x + GAP) - GAP) / 2.0;
                for (column, tile) in chunk.iter().enumerate() {
                    let min = pos2(
                        left + column as f32 * (size.x + GAP),
                        top + row as f32 * (size.y + GAP),
                    );
                    self.tile(ui, Rect::from_min_size(min, size), tile);
                }
            }
            return;
        };

        // Shared screen large, people in a strip beside it, or below when narrow.
        let below = area.width() < NARROW_STAGE;
        let strip = if below {
            (area.height() * 0.22).clamp(56.0, 96.0)
        } else {
            (area.width() * 0.22).clamp(120.0, 240.0)
        };
        let main = if below {
            Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - strip - GAP))
        } else {
            Rect::from_min_max(area.min, pos2(area.right() - strip - GAP, area.bottom()))
        };
        ui.painter().rect_filled(main, ds::RADIUS, Color32::BLACK);
        if let Some(texture) = self.textures.update(ui.ctx(), "share", &share.video) {
            paint_contain(ui, main.shrink(4.0), &texture);
        }
        let caption = if share.mine {
            "Bạn đang chia sẻ màn hình".to_owned()
        } else {
            format!("{} đang chia sẻ", share.owner)
        };
        name_pill(ui, main, &caption, None);

        let count = tiles.len() as f32;
        let size = if below {
            let width = ((area.width() - GAP * (count - 1.0)) / count).min(strip * 16.0 / 9.0);
            vec2(width, strip)
        } else {
            let height = ((area.height() - GAP * (count - 1.0)) / count).min(strip * 9.0 / 16.0);
            vec2(strip, height)
        };
        for (index, tile) in tiles.iter().enumerate() {
            let min = if below {
                pos2(
                    area.left() + index as f32 * (size.x + GAP),
                    main.bottom() + GAP,
                )
            } else {
                pos2(
                    main.right() + GAP,
                    area.top() + index as f32 * (size.y + GAP),
                )
            };
            self.tile(ui, Rect::from_min_size(min, size), tile);
        }
        ui.painter().rect_stroke(
            main,
            ds::RADIUS,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
    }

    fn tile(&mut self, ui: &mut Ui, rect: Rect, tile: &Tile) {
        let t = Tokens::of(ui);
        ui.painter().rect_filled(rect, ds::RADIUS, t.muted_bg);
        let texture = tile
            .video
            .as_ref()
            .and_then(|slot| self.textures.update(ui.ctx(), &tile.key, slot));
        match texture {
            Some(texture) => paint_cover(ui, rect, &texture),
            None => paint_initials(ui, rect, tile.name.trim_end_matches(" (bạn)")),
        }
        let stroke = if tile.speaking {
            Stroke::new(3.0, t.primary)
        } else {
            Stroke::new(1.0, t.border)
        };
        ui.painter()
            .rect_stroke(rect, ds::RADIUS, stroke, StrokeKind::Inside);
        name_pill(ui, rect, &tile.name, Some(tile.mic_on));
    }

    fn share_picker(&mut self, ui: &mut Ui) {
        let Some(sources) = self.picker.clone() else {
            return;
        };
        let t = Tokens::of(ui);
        let mut close = false;
        let mut chosen = None;
        let frame = egui::Frame::popup(ui.style()).inner_margin(ds::PAD_COMPACT as i8);
        let modal = egui::Modal::new(egui::Id::unique("share_picker")).frame(frame);
        let screen = ui.ctx().content_rect().size();
        let width = (screen.x - 80.0).min(460.0);
        let response = modal.show(ui.ctx(), |ui| {
            ui.set_width(width);
            ui.label(
                RichText::new("Chọn nội dung chia sẻ")
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            match &sources {
                None => {
                    ui.spinner();
                }
                Some(sources) if sources.is_empty() => {
                    banner(
                        ui,
                        Tone::Warn,
                        "Không tìm thấy màn hình hoặc cửa sổ nào. Hãy kiểm tra quyền ghi màn hình.",
                    );
                }
                Some(sources) => {
                    egui::ScrollArea::vertical()
                        .max_height((screen.y - 230.0).clamp(96.0, 340.0))
                        .show(ui, |ui| {
                            for window in [false, true] {
                                let mut group =
                                    sources.iter().filter(|s| s.window == window).peekable();
                                if group.peek().is_some() {
                                    ui.label(
                                        RichText::new(if window {
                                            "Cửa sổ"
                                        } else {
                                            "Màn hình"
                                        })
                                        .font(font_medium(ds::TEXT_SMALL))
                                        .color(t.muted_fg),
                                    );
                                }
                                for source in group {
                                    if source_row(ui, &source.title).clicked() {
                                        chosen = Some(source.clone());
                                    }
                                }
                            }
                        });
                }
            }
            if secondary_button(ui, "Huỷ", width).clicked() {
                close = true;
            }
        });
        if let Some(source) = chosen {
            self.command(Command::Share(ShareTarget::Source(source)));
            close = true;
        }
        if close || response.should_close() {
            self.picker = None;
        }
    }
}

fn source_row(ui: &mut Ui, title: &str) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ds::TAP_TARGET), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let fill = if response.hovered() || response.has_focus() {
        t.info_bg
    } else {
        t.muted_bg
    };
    ui.painter().rect_filled(rect, ds::RADIUS, fill);
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.left_center() + vec2(24.0, 0.0), vec2(20.0, 20.0)),
        Icon::Share,
        t.heading,
    );
    let galley = elided(
        ui,
        title,
        font_medium(ds::TEXT_SMALL),
        t.heading,
        rect.width() - 60.0,
    );
    let at = pos2(rect.left() + 46.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, t.heading);
    response
}

/// Name label in a tile corner; the mic-off mark has its own slot so a long
/// name is cut instead of running into it.
fn name_pill(ui: &mut Ui, tile: Rect, name: &str, mic_on: Option<bool>) {
    let muted = mic_on == Some(false);
    let icon_space = if muted { 22.0 } else { 0.0 };
    let max_text = tile.width() - 16.0 - 20.0 - icon_space;
    let galley = elided(
        ui,
        name,
        font_medium(ds::TEXT_BADGE),
        Color32::WHITE,
        max_text,
    );
    let size = vec2(galley.size().x + 20.0 + icon_space, 28.0);
    let pill = Rect::from_min_size(pos2(tile.left() + 8.0, tile.bottom() - 36.0), size);
    ui.painter()
        .rect_filled(pill, ds::RADIUS_SM, Color32::from_black_alpha(170));
    let mut x = pill.left() + 10.0;
    if muted {
        icons::paint(
            ui.painter(),
            Rect::from_min_size(pos2(x, pill.center().y - 8.0), vec2(16.0, 16.0)),
            Icon::MicOff,
            Color32::from_rgb(0xfc, 0xa5, 0xa5),
        );
        x += icon_space;
    }
    let at = pos2(x, pill.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, Color32::WHITE);
}

/// Count bubble in the top-right corner of a toolbar button.
fn badge(ui: &Ui, response: &egui::Response, count: usize) {
    let t = Tokens::of(ui);
    let center = response.rect.right_top() + vec2(-12.0, 10.0);
    ui.painter().circle_filled(center, 9.0, t.danger);
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        count.min(99).to_string(),
        font_bold(11.0),
        Color32::WHITE,
    );
}

fn pill(ui: &mut Ui, fill: Color32, color: Color32, text: &str) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(ds::RADIUS_PILL)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(font_medium(ds::TEXT_BADGE))
                    .color(color),
            );
        });
}

#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod room_tests;

#[cfg(test)]
mod tests {
    use super::{fit, grid};

    #[test]
    fn header_items_drop_from_the_least_important() {
        assert_eq!(
            fit(100.0, [40.0, 40.0, 0.0, 10.0]),
            [true, true, true, true]
        );
        assert_eq!(fit(70.0, [40.0, 40.0, 10.0]), [true, false, false]);
        assert_eq!(fit(-5.0, [1.0]), [false]);
    }

    #[test]
    fn grid_adapts_to_people_and_shape() {
        assert_eq!(grid(1, 1100.0, 500.0).0, 1);
        assert_eq!(grid(2, 1100.0, 500.0).0, 2);
        assert_eq!(grid(3, 900.0, 600.0).0, 2);
        assert_eq!(grid(4, 900.0, 600.0).0, 2);
        assert_eq!(grid(2, 400.0, 800.0).0, 1);
        let (columns, width) = grid(4, 560.0, 500.0);
        assert!(width * columns as f32 <= 560.0);
    }
}
