//! M9/M10 room surfaces: the guest's waiting screen, the organizer's lobby requests, the
//! participant panel (roles, raised hands, attendance) and the floating reactions.
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Ui, pos2, vec2};

use crate::app::App;
use crate::fonts::{font_bold, font_medium};
use crate::icons::{self, Icon};
use crate::room::{self, ParticipantState, Role, RoomParticipant};
use crate::theme::{Tokens, ds};
use crate::widgets::{
    Tone, banner, card, elided, icon_button, paint_initials, primary_button, secondary_button,
};

/// Lobby requests shown over the stage before "Xem tất cả".
const STAGE_REQUESTS: usize = 3;

impl App {
    /// Waiting screen of a guest in the lobby (and the refusal that ends it).
    pub(crate) fn lobby_wait_screen(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        egui::Panel::top("lobby_header")
            .exact_size(ds::TOPBAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(t.card)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    self.brand(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.theme_toggle(ui);
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.bg).inner_margin(ds::GAP))
            .show(ui, |ui| {
                let width = (ui.available_width() - 2.0 * ds::GAP).clamp(240.0, 440.0);
                ui.add_space((ui.available_height() / 4.0).max(0.0));
                ui.vertical_centered(|ui| {
                    card()(&t).show(ui, |ui| {
                        ui.set_width(width);
                        ui.vertical_centered(|ui| {
                            let title = self
                                .meeting
                                .as_ref()
                                .map(|m| m.title.clone())
                                .unwrap_or_else(|| self.code.clone());
                            ui.label(
                                RichText::new(title)
                                    .font(font_bold(ds::TEXT_H3))
                                    .color(t.heading),
                            );
                            ui.add_space(ds::GAP_COMPACT);
                            if self.room.denied {
                                banner(
                                    ui,
                                    Tone::Error,
                                    "Người tổ chức đã từ chối yêu cầu tham gia của bạn.",
                                );
                                ui.add_space(ds::GAP_COMPACT);
                                if primary_button(ui, "Quay lại", width).clicked() {
                                    self.leave();
                                }
                            } else {
                                ui.spinner();
                                ui.add_space(ds::GAP_COMPACT);
                                ui.label(
                                    RichText::new("Đang chờ người tổ chức cho vào…")
                                        .font(font_medium(ds::TEXT_LABEL))
                                        .color(t.heading),
                                );
                                ui.label(
                                    RichText::new(
                                        "Bạn sẽ vào cuộc họp ngay khi được chấp nhận. Mic và camera chưa được bật.",
                                    )
                                    .font(font_medium(ds::TEXT_SMALL))
                                    .color(t.muted_fg),
                                );
                                ui.add_space(ds::GAP_COMPACT);
                                if secondary_button(ui, "Rời phòng chờ", width).clicked() {
                                    self.cancel_wait();
                                }
                            }
                        });
                    });
                });
            });
    }

    /// Organizer and co-host: who waits, over the stage.
    pub(crate) fn lobby_requests(&mut self, ui: &mut Ui) {
        if !self.my_role().is_some_and(Role::can_manage) {
            return;
        }
        let t = Tokens::of(ui);
        let waiting: Vec<RoomParticipant> = room::waiting(&self.room.participants)
            .into_iter()
            .cloned()
            .collect();
        if waiting.is_empty() {
            return;
        }
        let mut admit = None;
        let mut deny = None;
        for person in waiting.iter().take(STAGE_REQUESTS) {
            egui::Frame::new()
                .fill(t.card)
                .stroke(egui::Stroke::new(1.0, t.border))
                .corner_radius(ds::RADIUS)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let name = format!("{} đang chờ vào", person.user.display_name);
                        let room_left = (ui.available_width() - 2.0 * 96.0 - 16.0).max(60.0);
                        let galley =
                            elided(ui, &name, font_medium(ds::TEXT_SMALL), t.heading, room_left);
                        ui.add(egui::Label::new(galley));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if primary_button(ui, "Cho vào", 88.0).clicked() {
                                admit = Some(person.id.clone());
                            }
                            if secondary_button(ui, "Từ chối", 88.0).clicked() {
                                deny = Some(person.id.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
        if waiting.len() > STAGE_REQUESTS {
            let more = waiting.len() - STAGE_REQUESTS;
            if secondary_button(ui, &format!("Xem thêm {more} người đang chờ"), 240.0).clicked()
            {
                self.open_people();
            }
        }
        if let Some(id) = admit {
            self.admit(id);
        }
        if let Some(id) = deny {
            self.deny(id);
        }
    }

    pub(crate) fn open_people(&mut self) {
        self.room.show_people = true;
        self.show_chat = false;
        self.ime.reset();
    }

    /// The participant panel: raised hands, lobby, people with roles.
    pub(crate) fn people_panel(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let mine = self.my_role();
        let manage = mine.is_some_and(Role::can_manage);
        let own_id = self.participant_id.clone();
        let list = self.room.participants.clone();
        let present = room::present(&list);
        let queue = room::hand_queue(&list);
        let waiting = room::waiting(&list);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Mọi người ({})", present.len()))
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Đóng danh sách người").clicked() {
                    self.room.show_people = false;
                }
            });
        });
        ui.separator();
        if let Some(error) = self.room.error {
            banner(ui, Tone::Error, error);
        }

        if let Some(note) = &self.room.export_note {
            banner(ui, Tone::Info, note);
        }

        let mut act: Option<PeopleAction> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if manage && !waiting.is_empty() {
                    section(ui, &format!("Đang chờ vào ({})", waiting.len()));
                    for p in &waiting {
                        row(ui, p, false, None, |ui| {
                            if primary_button(ui, "Cho vào", 88.0).clicked() {
                                act = Some(PeopleAction::Admit(p.id.clone()));
                            }
                            if secondary_button(ui, "Từ chối", 88.0).clicked() {
                                act = Some(PeopleAction::Deny(p.id.clone()));
                            }
                        });
                    }
                }
                if !queue.is_empty() {
                    section(ui, &format!("Giơ tay ({})", queue.len()));
                    for (index, p) in queue.iter().enumerate() {
                        row(ui, p, p.id == own_id, Some(index + 1), |ui| {
                            if manage && secondary_button(ui, "Hạ tay", 88.0).clicked() {
                                act = Some(PeopleAction::LowerHand(p.id.clone()));
                            }
                        });
                    }
                }
                section(ui, "Trong cuộc họp");
                for p in &present {
                    let me = p.id == own_id;
                    row(ui, p, me, None, |ui| {
                        if me {
                            return;
                        }
                        let Some(mine) = mine else { return };
                        let roles = mine.assignable(p.role);
                        if !roles.is_empty() {
                            ui.menu_button("Vai trò", |ui| {
                                for role in roles {
                                    let label = if *role == p.role {
                                        format!("✓ {}", role.label())
                                    } else {
                                        role.label().to_owned()
                                    };
                                    if ui.button(label).clicked() {
                                        act = Some(PeopleAction::Role(p.id.clone(), *role));
                                        ui.close();
                                    }
                                }
                            });
                        }
                        if mine.can_remove(p.role) && secondary_button(ui, "Mời ra", 80.0).clicked()
                        {
                            act = Some(PeopleAction::Remove(p.id.clone()));
                        }
                    });
                }
                if manage {
                    ui.add_space(ds::GAP_COMPACT);
                    let label = if self.room.exporting {
                        "Đang xuất…"
                    } else {
                        "Xuất điểm danh (CSV)"
                    };
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                        icons::paint(ui.painter(), rect, Icon::Download, t.heading);
                        if secondary_button(ui, label, 200.0).clicked() {
                            act = Some(PeopleAction::Export);
                        }
                    });
                }
            });
        match act {
            Some(PeopleAction::Admit(id)) => self.admit(id),
            Some(PeopleAction::Deny(id)) => self.deny(id),
            Some(PeopleAction::LowerHand(id)) => self.lower_hand(id),
            Some(PeopleAction::Role(id, role)) => self.change_role(id, role),
            Some(PeopleAction::Remove(id)) => self.remove_participant(id),
            Some(PeopleAction::Export) => self.export_attendance(),
            None => {}
        }
    }

    /// Reactions rise from the bottom of the stage and fade.
    pub(crate) fn paint_reactions(&self, ui: &Ui, area: Rect) {
        let now = std::time::Instant::now();
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("meeting_reactions"),
        ));
        for f in &self.room.floating {
            let age =
                now.duration_since(f.at).as_secs_f32() / room::REACTION_LIFETIME.as_secs_f32();
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let x = area.left() + 40.0 + f.lane * (area.width() - 120.0).max(0.0);
            let y = area.bottom() - 40.0 - age * (area.height() * 0.7);
            let alpha = if age > 0.7 { (1.0 - age) / 0.3 } else { 1.0 };
            painter.text(
                pos2(x, y),
                Align2::CENTER_CENTER,
                &f.emoji,
                font_medium(34.0),
                Color32::WHITE.gamma_multiply(alpha),
            );
            painter.text(
                pos2(x, y + 26.0),
                Align2::CENTER_CENTER,
                &f.name,
                font_medium(ds::TEXT_BADGE),
                Color32::WHITE.gamma_multiply(alpha),
            );
        }
    }
}

enum PeopleAction {
    Admit(String),
    Deny(String),
    LowerHand(String),
    Role(String, Role),
    Remove(String),
    Export,
}

fn section(ui: &mut Ui, title: &str) {
    let t = Tokens::of(ui);
    ui.add_space(ds::GAP_COMPACT);
    ui.label(
        RichText::new(title)
            .font(font_medium(ds::TEXT_SMALL))
            .color(t.muted_fg),
    );
}

/// Avatar, name, role line and the actions the caller adds on the right/below.
fn row(
    ui: &mut Ui,
    person: &RoomParticipant,
    me: bool,
    queue_position: Option<usize>,
    actions: impl FnOnce(&mut Ui),
) {
    let t = Tokens::of(ui);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (avatar, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        paint_initials(ui, avatar, &person.user.display_name);
        ui.vertical(|ui| {
            let name = if me {
                format!("{} (bạn)", person.user.display_name)
            } else {
                person.user.display_name.clone()
            };
            let galley = elided(
                ui,
                &name,
                font_medium(ds::TEXT_SMALL),
                t.heading,
                (ui.available_width() - 28.0).max(60.0),
            );
            ui.horizontal(|ui| {
                if let Some(n) = queue_position {
                    ui.label(
                        RichText::new(format!("{n}."))
                            .font(font_bold(ds::TEXT_SMALL))
                            .color(t.primary),
                    );
                }
                ui.add(egui::Label::new(galley));
                if person.hand_raised_at.is_some() {
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), rect, Icon::Hand, t.wait_fg);
                }
            });
            if person.state == ParticipantState::Admitted {
                ui.label(
                    RichText::new(person.role.label())
                        .font(font_medium(ds::TEXT_BADGE))
                        .color(t.muted_fg),
                );
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.add_space(44.0);
        actions(ui);
    });
}
