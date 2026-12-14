//! The room: tiles, shared screen, toolbar and share picker.
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::app::App;
use crate::fonts::{font_bold, font_medium};
use crate::icons::{self, Icon};
use crate::media::{
    FrameSlot,
    screen::ShareTarget,
    session::{Command, Status, View},
};
use crate::theme::{Tokens, ds};
use crate::widgets::{
    TOOL_SIZE, Tone, ToolStyle, banner, elided, icon_button, paint_contain, paint_cover,
    paint_initials, primary_button, secondary_button, tool_button,
};

struct Tile {
    key: String,
    name: String,
    mic_on: bool,
    speaking: bool,
    video: Option<FrameSlot>,
}

const GAP: f32 = 12.0;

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
        let t = Tokens::of(ui);
        let Some(view) = self.session.as_ref().map(|s| s.view()) else {
            self.leave();
            return;
        };
        let chat = self.chat.as_ref().map(|c| c.view()).unwrap_or_default();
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
            .show(ui, |ui| self.header(ui, &view, chat.online));
        egui::Panel::bottom("meeting_toolbar")
            .exact_size(TOOL_SIZE.y + 24.0)
            .frame(egui::Frame::new().fill(t.card).inner_margin(12))
            .show(ui, |ui| {
                let unread = chat.messages.len().saturating_sub(self.read_messages);
                self.toolbar(ui, &view, unread);
            });
        if self.show_chat {
            egui::Panel::right("chat_panel")
                .exact_size(340.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(t.card).inner_margin(12))
                .show(ui, |ui| self.chat_panel(ui, &chat));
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
                self.stage(ui, &view);
            });
        self.share_picker(ui);
    }

    fn header(&mut self, ui: &mut Ui, view: &View, chat_online: bool) {
        let t = Tokens::of(ui);
        ui.horizontal_centered(|ui| {
            self.brand(ui);
            ui.separator();
            ui.label("Mã phòng");
            ui.label(
                RichText::new(&self.code)
                    .font(font_bold(ds::TEXT_LABEL))
                    .color(t.heading),
            );
            if icon_button(ui, Icon::Copy, "Sao chép mã phòng").clicked() {
                ui.ctx().copy_text(self.code.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.theme_toggle(ui);
                ui.label(format!("{} người", view.peers.len() + 1));
                if view.status == Status::Reconnecting {
                    pill(ui, t.wait_bg, t.wait_fg, "Đang kết nối lại…");
                } else if !chat_online {
                    pill(ui, t.wait_bg, t.wait_fg, "Đang kết nối lại trò chuyện…");
                }
                if self.config.synthetic {
                    pill(ui, t.info_bg, t.info_fg, "Chế độ thử");
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, view: &View, unread: usize) {
        let connected = view.status != Status::Failed;
        let width = 5.0 * TOOL_SIZE.x + 4.0 * GAP;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            ui.add_enabled_ui(connected && view.mic_available, |ui| {
                let (icon, hint, style) = if view.mic_on {
                    (Icon::Mic, "Tắt micrô", ToolStyle::Normal)
                } else {
                    (Icon::MicOff, "Bật micrô", ToolStyle::Off)
                };
                if tool_button(ui, icon, "Mic", hint, style).clicked() {
                    self.settings.mic_off = view.mic_on;
                    self.command(Command::Mic(!view.mic_on));
                }
            });
            ui.add_enabled_ui(connected && view.camera_available, |ui| {
                let (icon, hint, style) = if view.cam_on {
                    (Icon::Camera, "Tắt máy ảnh", ToolStyle::Normal)
                } else {
                    (Icon::CameraOff, "Bật máy ảnh", ToolStyle::Off)
                };
                if tool_button(ui, icon, "Camera", hint, style).clicked() {
                    self.settings.camera_off = view.cam_on;
                    self.command(Command::Camera(!view.cam_on));
                }
            });
            ui.add_enabled_ui(connected, |ui| {
                let (icon, hint, style) = if view.sharing {
                    (Icon::StopShare, "Dừng chia sẻ", ToolStyle::Active)
                } else {
                    (
                        Icon::Share,
                        "Chia sẻ màn hình hoặc cửa sổ",
                        ToolStyle::Normal,
                    )
                };
                if tool_button(ui, icon, "Chia sẻ", hint, style).clicked() {
                    self.share_clicked();
                }
            });
            let style = if self.show_chat {
                ToolStyle::Active
            } else {
                ToolStyle::Normal
            };
            let response = tool_button(ui, Icon::Chat, "Trò chuyện", "Trò chuyện", style);
            if unread > 0 {
                let t = Tokens::of(ui);
                let center = response.rect.right_top() + vec2(-12.0, 10.0);
                ui.painter().circle_filled(center, 9.0, t.danger);
                ui.painter().text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    unread.min(99).to_string(),
                    font_bold(11.0),
                    Color32::WHITE,
                );
            }
            if response.clicked() {
                self.show_chat = !self.show_chat;
                self.ime.reset();
            }
            if tool_button(ui, Icon::Leave, "Rời phòng", "Rời phòng", ToolStyle::Danger).clicked()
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

        // Shared screen large, people in a strip beside it.
        let strip = (area.width() * 0.22).clamp(150.0, 240.0);
        let main = Rect::from_min_max(area.min, pos2(area.right() - strip - GAP, area.bottom()));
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

        let height = ((area.height() - GAP * (tiles.len() - 1) as f32) / tiles.len() as f32)
            .min(strip * 9.0 / 16.0);
        for (index, tile) in tiles.iter().enumerate() {
            let min = pos2(
                main.right() + GAP,
                area.top() + index as f32 * (height + GAP),
            );
            self.tile(ui, Rect::from_min_size(min, vec2(strip, height)), tile);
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
        let response = modal.show(ui.ctx(), |ui| {
            ui.set_width(460.0);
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
                        .max_height(340.0)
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
            if secondary_button(ui, "Huỷ", 460.0).clicked() {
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
mod tests {
    use super::grid;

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
