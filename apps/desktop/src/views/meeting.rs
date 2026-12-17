//! The room: tiles, shared screen, toolbar and share picker.
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::app::App;
use crate::fonts::{font_bold, font_medium};
use crate::icons::{self, Icon};
use crate::media::{
    FrameSlot,
    screen::ShareTarget,
    session::{Command, Quality, Status, View},
};
use crate::room::{self, Layout, Menu};
use crate::sync::SyncStatus;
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
    /// Place in the raised-hand queue (1 = first).
    hand: Option<usize>,
}

const GAP: f32 = 12.0;
/// Diameter of the network indicator in a very narrow window.
const DOT: f32 = 12.0;
/// Below this stage width the people strip moves under the shared screen.
const NARROW_STAGE: f32 = 480.0;

/// Small windows get an icon-only toolbar.
fn compact(ctx: &egui::Context) -> bool {
    let size = ctx.content_rect().size();
    // Eleven controls: captions only fit in a wide window.
    size.x < 1080.0 || size.y < 540.0
}

/// The connection as the indicator shows it.
fn network(view: &View) -> Quality {
    if view.status == Status::Reconnecting {
        Quality::Lost
    } else {
        view.quality
    }
}

/// A coloured dot named by `label`.
fn dot(ui: &mut Ui, color: Color32, label: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(DOT, DOT), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    ui.painter().circle_filled(rect.center(), DOT / 2.0, color);
    response.on_hover_text(label);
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
        // Meeting chat runs on the sync socket.
        let chat_online = self
            .sync
            .as_ref()
            .is_none_or(|s| s.snapshot().status == SyncStatus::Online);
        self.meeting_layout(ui, &view, chat_online);
    }

    pub(crate) fn meeting_layout(&mut self, ui: &mut Ui, view: &View, chat_online: bool) {
        let t = Tokens::of(ui);
        let compact = compact(ui.ctx());
        let unread = self
            .sync
            .as_ref()
            .zip(self.meeting.as_ref())
            .and_then(|(sync, m)| {
                let store = sync.snapshot();
                store
                    .conversations
                    .get(&m.conversation_id)
                    .map(|c| c.unread_count(&store.me.id) as usize)
            })
            .unwrap_or(0);

        egui::Panel::top("meeting_header")
            .exact_size(ds::TOPBAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(t.card)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| self.header(ui, view, chat_online));
        egui::Panel::bottom("meeting_toolbar")
            .exact_size(tool_size(compact).y + 24.0)
            .frame(egui::Frame::new().fill(t.card).inner_margin(12))
            .show(ui, |ui| {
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
                        self.chat_panel(ui);
                    }
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.bg).inner_margin(GAP))
            .show(ui, |ui| {
                // What a recording shows: the stage, without chat or the people list.
                self.recording.stage = Some(ui.max_rect());
                self.recording_banner(ui);
                if view.status == Status::Failed {
                    self.lost(ui);
                    return;
                }
                if let Some(notice) = &view.notice {
                    banner(ui, Tone::Warn, notice);
                }
                if network(view) == Quality::Poor {
                    banner(
                        ui,
                        Tone::Warn,
                        "Mạng yếu: hình ảnh có thể tạm dừng để giữ âm thanh ổn định.",
                    );
                }
                if let Some(note) = &self.room.export_note
                    && !self.room.show_people
                {
                    banner(ui, Tone::Info, note);
                }
                self.lobby_requests(ui);
                let area = ui.available_rect_before_wrap();
                self.stage(ui, view);
                self.paint_reactions(ui, area);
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
        let in_call = self.calls.current.is_some();
        let title = if in_call {
            self.call_title()
        } else {
            self.code.clone()
        };
        let code = elided(ui, &title, font_bold(ds::TEXT_LABEL), t.heading, 160.0);
        let (quality, quality_bg, quality_fg) = match network(view) {
            Quality::Good => ("Kết nối tốt", t.ok_bg, t.ok_fg),
            Quality::Poor => ("Mạng yếu", t.wait_bg, t.wait_fg),
            Quality::Lost => ("Mất kết nối", t.bad_bg, t.bad_fg),
        };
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
            // Leave room for at least the dot of the network indicator.
            if pill_width(ui, label) > left - item(DOT) {
                status = Some("Đang nối lại…");
            }
            left -= pill_width(ui, status.unwrap_or_default());
        }
        // The network indicator always shows: as a dot when its words do not fit.
        let quality_words = pill_width(ui, quality) <= left;
        left -= if quality_words {
            pill_width(ui, quality)
        } else {
            item(DOT)
        };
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
            if show_code_label && !in_call {
                ui.label("Mã phòng");
            }
            ui.add(egui::Label::new(code));
            let (label, text) = match &self.meeting {
                Some(m) => ("Sao chép liên kết", m.join_url.clone()),
                None => ("Sao chép mã phòng", self.code.clone()),
            };
            if !in_call && icon_button(ui, Icon::Copy, label).clicked() {
                ui.ctx().copy_text(text);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.theme_toggle(ui);
                if show_count {
                    ui.label(count);
                }
                if quality_words {
                    pill(ui, quality_bg, quality_fg, quality);
                } else {
                    dot(ui, quality_fg, quality);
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
        // Roles, hand and reactions need a signed-in meeting; a call has none, nor a chat.
        let in_call = self.calls.current.is_some();
        let roomy = self.auth.is_some() && !in_call;
        let buttons = if roomy {
            11
        } else if in_call {
            6
        } else {
            7
        };
        let across = buttons as f32 * tool_size(compact).x;
        // Narrow windows close up the row so that every button stays on screen.
        let gap = ((ui.available_width() - across) / (buttons - 1) as f32)
            .clamp(2.0, if compact { 4.0 } else { 8.0 });
        let width = across + (buttons - 1) as f32 * gap;
        let button = |ui: &mut Ui, icon, label, hint, style| {
            tool_button(ui, icon, label, hint, style, compact)
        };
        let block = room::share_block(self.my_role()).or(view
            .share_denied
            .then_some("Bạn không có quyền chia sẻ màn hình"));
        let hand_up = self.participant_hand_raised();
        let waiting = if self.my_role().is_some_and(room::Role::can_manage) {
            room::waiting(&self.room.participants).len()
        } else {
            0
        };
        let (mut react_anchor, mut layout_anchor) = (None, None);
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
                ui.add_enabled_ui(connected, |ui| {
                    let (hint, style) = if hand_up {
                        ("Hạ tay", ToolStyle::Active)
                    } else {
                        ("Giơ tay", ToolStyle::Normal)
                    };
                    if button(ui, Icon::Hand, "Giơ tay", hint, style).clicked() {
                        self.set_hand(!hand_up);
                    }
                    let open = self.room.menu == Some(Menu::Reactions);
                    let style = if open {
                        ToolStyle::Active
                    } else {
                        ToolStyle::Normal
                    };
                    let response = button(ui, Icon::Smile, "Cảm xúc", "Gửi cảm xúc", style);
                    if response.clicked() {
                        self.room.menu = (!open).then_some(Menu::Reactions);
                    }
                    react_anchor = Some(response.rect);
                });
            }
            if roomy {
                self.record_button(ui, connected, compact);
            }
            ui.add_enabled_ui(connected, |ui| {
                let style = if self.device_check.open {
                    ToolStyle::Active
                } else {
                    ToolStyle::Normal
                };
                if button(
                    ui,
                    Icon::Settings,
                    "Thiết bị",
                    "Đổi mic, loa, camera",
                    style,
                )
                .clicked()
                {
                    self.device_check.open = !self.device_check.open;
                }
            });
            let open = self.room.menu == Some(Menu::Layout);
            let style = if open {
                ToolStyle::Active
            } else {
                ToolStyle::Normal
            };
            let response = button(ui, Icon::Layout, "Bố cục", "Đổi bố cục hiển thị", style);
            if response.clicked() {
                self.room.menu = (!open).then_some(Menu::Layout);
            }
            layout_anchor = Some(response.rect);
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
            if !in_call {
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
            }
            let leave = if in_call {
                "Kết thúc"
            } else {
                "Rời phòng"
            };
            if button(ui, Icon::Leave, leave, leave, ToolStyle::Danger).clicked() {
                self.leave();
            }
        });
        match (self.room.menu, react_anchor, layout_anchor) {
            (Some(Menu::Reactions), Some(anchor), _) => self.reaction_menu(ui, anchor),
            (Some(Menu::Layout), _, Some(anchor)) => self.layout_menu(ui, anchor),
            _ => {}
        }
    }

    /// Whether my own hand is up (from the room list).
    fn participant_hand_raised(&self) -> bool {
        let own = &self.participant_id;
        self.room
            .participants
            .iter()
            .any(|p| &p.id == own && p.hand_raised_at.is_some())
    }

    fn menu_frame(anchor: Rect, id: &'static str, width: f32) -> egui::Area {
        egui::Area::new(egui::Id::unique(id))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(anchor.center().x - width / 2.0, anchor.top() - 8.0))
            .pivot(egui::Align2::LEFT_BOTTOM)
    }

    fn reaction_menu(&mut self, ui: &mut Ui, anchor: Rect) {
        let mut picked = None;
        let width = 5.0 * 48.0 + 24.0;
        let area = Self::menu_frame(anchor, "reaction_menu", width);
        let response = area.show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for emoji in room::MEETING_EMOJI {
                        let button = egui::Button::new(RichText::new(emoji).size(24.0))
                            .min_size(vec2(44.0, 44.0));
                        if ui.add(button).on_hover_text("Gửi cảm xúc").clicked() {
                            picked = Some(emoji);
                        }
                    }
                });
            });
        });
        if let Some(emoji) = picked {
            self.send_reaction(emoji);
        }
        if response.response.clicked_elsewhere()
            && !anchor.contains(ui.ctx().pointer_latest_pos().unwrap_or_default())
        {
            self.room.menu = None;
        }
    }

    fn layout_menu(&mut self, ui: &mut Ui, anchor: Rect) {
        let mut picked = None;
        let has_pin = self.room.pinned.is_some();
        let area = Self::menu_frame(anchor, "layout_menu", 220.0);
        let response = area.show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(200.0);
                for layout in Layout::ALL {
                    let current = self.room.layout == layout;
                    let label = if current {
                        format!("✓ {}", layout.label())
                    } else {
                        layout.label().to_owned()
                    };
                    let enabled = layout != Layout::Pin || has_pin;
                    let response = ui.add_enabled(enabled, egui::Button::new(label));
                    let response = if enabled {
                        response
                    } else {
                        response.on_disabled_hover_text("Nhấn vào hình một người để ghim")
                    };
                    if response.clicked() {
                        picked = Some(layout);
                    }
                }
            });
        });
        if let Some(layout) = picked {
            self.room.layout = layout;
            self.room.menu = None;
        }
        if response.response.clicked_elsewhere()
            && !anchor.contains(ui.ctx().pointer_latest_pos().unwrap_or_default())
        {
            self.room.menu = None;
        }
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
        let queue = room::hand_queue(&self.room.participants);
        let hand = |id: &str| queue.iter().position(|p| p.id == id).map(|i| i + 1);
        let mut tiles = vec![Tile {
            key: "self".into(),
            name: format!("{} (bạn)", self.settings.name.trim()),
            mic_on: view.mic_on,
            speaking: false,
            video: view.local_video.clone().filter(|_| view.cam_on),
            hand: hand(&self.participant_id),
        }];
        tiles.extend(view.peers.iter().map(|peer| Tile {
            key: peer.id.clone(),
            name: peer.name.clone(),
            mic_on: peer.mic_on,
            speaking: peer.speaking,
            video: peer.video.clone().filter(|_| peer.cam_on),
            hand: hand(room::participant_of(&peer.id)),
        }));
        tiles
    }

    fn stage(&mut self, ui: &mut Ui, view: &View) {
        let t = Tokens::of(ui);
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let tiles = self.tiles(view);
        if let Some(peer) = view.peers.iter().find(|p| p.speaking) {
            self.room.speaker = Some(peer.id.clone());
        }

        if let Some(share) = &view.share {
            // Shared screen large, people in a strip beside it, or below when narrow.
            let (main, rects) = split_stage(area, tiles.len());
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
            for (tile, rect) in tiles.iter().zip(rects) {
                self.tile(ui, rect, tile);
            }
            ui.painter().rect_stroke(
                main,
                ds::RADIUS,
                Stroke::new(1.0, t.border),
                StrokeKind::Inside,
            );
            return;
        }

        let keys: Vec<String> = tiles.iter().map(|tile| tile.key.clone()).collect();
        let main_key = room::main_tile(
            self.room.layout,
            &keys,
            self.room.speaker.as_deref(),
            self.room.pinned.as_deref(),
        );
        if let Some(main_key) = main_key {
            // Speaker and pinned layouts: one large tile, the others in the strip.
            let others: Vec<&Tile> = tiles.iter().filter(|tile| tile.key != main_key).collect();
            let (main, rects) = split_stage(area, others.len());
            if let Some(tile) = tiles.iter().find(|tile| tile.key == main_key) {
                self.tile(ui, main, tile);
            }
            for (tile, rect) in others.into_iter().zip(rects) {
                self.tile(ui, rect, tile);
            }
            return;
        }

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
    }

    /// Click a tile to pin it large; click the pinned one to go back to the gallery.
    fn toggle_pin(&mut self, key: &str) {
        if self.room.pinned.as_deref() == Some(key) && self.room.layout == Layout::Pin {
            self.room.pinned = None;
            self.room.layout = Layout::Gallery;
        } else {
            self.room.pinned = Some(key.to_owned());
            self.room.layout = Layout::Pin;
        }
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
        let pinned = self.room.layout == Layout::Pin
            && self.room.pinned.as_deref() == Some(tile.key.as_str());
        if let Some(position) = tile.hand {
            hand_badge(ui, rect, position);
        }
        if pinned {
            let spot = Rect::from_min_size(
                pos2(rect.right() - 30.0, rect.top() + 8.0),
                vec2(22.0, 22.0),
            );
            ui.painter().rect_filled(
                spot.expand(3.0),
                ds::RADIUS_SM,
                Color32::from_black_alpha(170),
            );
            icons::paint(ui.painter(), spot, Icon::Pin, Color32::WHITE);
        }
        let response = ui.interact(
            rect,
            ui.scope_id().with(("meeting_tile", tile.key.as_str())),
            Sense::click(),
        );
        let hint = if pinned {
            "Bỏ ghim"
        } else {
            "Ghim vào khung lớn"
        };
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{hint}: {}", tile.name))
        });
        if response.clicked() {
            self.toggle_pin(&tile.key);
        }
        response.on_hover_text(hint);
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

/// The large area and the strip of `count` small tiles beside it (below it when narrow).
pub(crate) fn split_stage(area: Rect, count: usize) -> (Rect, Vec<Rect>) {
    if count == 0 {
        return (area, Vec::new());
    }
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
    let count_f = count as f32;
    let size = if below {
        let width = ((area.width() - GAP * (count_f - 1.0)) / count_f).min(strip * 16.0 / 9.0);
        vec2(width, strip)
    } else {
        let height = ((area.height() - GAP * (count_f - 1.0)) / count_f).min(strip * 9.0 / 16.0);
        vec2(strip, height)
    };
    let rects = (0..count)
        .map(|index| {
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
            Rect::from_min_size(min, size)
        })
        .collect();
    (main, rects)
}

/// Raised hand with its place in the queue, top-left of a tile.
fn hand_badge(ui: &mut Ui, tile: Rect, position: usize) {
    let t = Tokens::of(ui);
    let pill = Rect::from_min_size(pos2(tile.left() + 8.0, tile.top() + 8.0), vec2(48.0, 26.0));
    ui.painter().rect_filled(pill, ds::RADIUS_PILL, t.wait_bg);
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pill.left_center() + vec2(15.0, 0.0), vec2(16.0, 16.0)),
        Icon::Hand,
        t.wait_fg,
    );
    ui.painter().text(
        pill.right_center() - vec2(12.0, 0.0),
        egui::Align2::CENTER_CENTER,
        position.to_string(),
        font_bold(ds::TEXT_BADGE),
        t.wait_fg,
    );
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
