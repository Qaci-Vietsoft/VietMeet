//! Nhóm view (M6): team list with expandable channels, create team and channel dialogs,
//! member management, and the channel view that reuses the conversation view.
use eframe::egui::{
    self, Align, Align2, Color32, Frame, Layout, Margin, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use vietmeet_client::v1::User;

use crate::app::App;
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::teams::{Channel, Team, TeamRole};
use crate::theme::{Tokens, ds};
use crate::views::shell::empty_state;
use crate::widgets::{
    Tone, banner, elided, icon_button, initials, primary_button, secondary_button,
};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum TeamDialogKind {
    #[default]
    Closed,
    NewTeam,
    /// New channel in the team with this id.
    NewChannel(String),
}

#[derive(Default)]
pub struct TeamDialog {
    pub kind: TeamDialogKind,
    pub name: String,
    pub description: String,
    pub private: bool,
    /// Extra people of a private channel (the creator is always in).
    pub selected: Vec<String>,
    pub busy: bool,
    pub error: Option<&'static str>,
}

impl TeamDialog {
    pub fn open(&mut self, kind: TeamDialogKind) {
        *self = Self {
            kind,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }
}

/// Directory search of the "add member" box.
#[derive(Default)]
pub struct PeoplePicker {
    pub query: String,
    pub last_queried: Option<String>,
    pub results: Vec<User>,
    pub loading: bool,
}

enum ListAction {
    Toggle(String),
    Channel(String, String),
    NewChannel(String),
    Members(String),
}

enum MemberAction {
    SetRole(String, TeamRole),
    Remove(String),
    Add(User),
    Back,
}

impl App {
    pub(crate) fn teams_list_pane(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        if !self.teams.loaded && !self.teams.loading {
            self.reload_teams();
        }
        let mut action: Option<ListAction> = None;
        let mut new_team = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Nhóm")
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Plus, "Nhóm mới").clicked() {
                    new_team = true;
                }
            });
        });
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("teams_list_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Some(error) = self.teams.error {
                    banner(ui, Tone::Error, error);
                    ui.add_space(6.0);
                }
                if self.teams.teams.is_empty() {
                    ui.add_space(ds::GAP);
                    ui.vertical_centered(|ui| {
                        let text = if self.teams.loaded {
                            "Bạn chưa thuộc nhóm nào."
                        } else {
                            "Đang tải…"
                        };
                        ui.label(RichText::new(text).color(t.muted_fg));
                        if self.teams.loaded {
                            ui.add_space(8.0);
                            if primary_button(ui, "Tạo nhóm đầu tiên", 220.0).clicked() {
                                new_team = true;
                            }
                        }
                    });
                    return;
                }
                let me = self
                    .auth
                    .as_ref()
                    .map(|a| a.user.id.clone())
                    .unwrap_or_default();
                for team in &self.teams.teams {
                    let open = self.teams.expanded.contains(&team.id);
                    let role = team.role_of(&me);
                    if team_row(ui, team, open, role).clicked() {
                        action = Some(ListAction::Toggle(team.id.clone()));
                    }
                    if !open {
                        ui.add_space(2.0);
                        continue;
                    }
                    for c in self.teams.channels.get(&team.id).into_iter().flatten() {
                        let selected = self
                            .teams
                            .selected
                            .as_ref()
                            .is_some_and(|(_, id)| *id == c.id)
                            && self.teams.members_of.is_none();
                        if channel_row(ui, c, selected).clicked() {
                            action = Some(ListAction::Channel(team.id.clone(), c.id.clone()));
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        if secondary_button(ui, "Thêm kênh", 120.0).clicked() {
                            action = Some(ListAction::NewChannel(team.id.clone()));
                        }
                        if secondary_button(ui, "Thành viên", 120.0).clicked() {
                            action = Some(ListAction::Members(team.id.clone()));
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        if new_team {
            self.team_dialog.open(TeamDialogKind::NewTeam);
        }
        match action {
            Some(ListAction::Toggle(id)) if !self.teams.expanded.remove(&id) => {
                self.teams.expanded.insert(id);
            }
            Some(ListAction::Toggle(_)) => {}
            Some(ListAction::Channel(team, channel)) => self.select_channel(&team, &channel),
            Some(ListAction::NewChannel(team)) => {
                self.team_dialog.open(TeamDialogKind::NewChannel(team));
            }
            Some(ListAction::Members(team)) => {
                self.team_people = PeoplePicker::default();
                self.teams.members_of = Some(team);
            }
            None => {}
        }
    }

    pub(crate) fn teams_content_pane(&mut self, ui: &mut Ui) {
        if let Some(team_id) = self.teams.members_of.clone() {
            self.members_panel(ui, &team_id);
            return;
        }
        let selected = self
            .teams
            .selected_channel()
            .map(|(team, channel)| (team.clone(), channel.clone()));
        let Some((team, channel)) = selected else {
            empty_state(
                ui,
                Icon::Users,
                "Nhóm",
                "Chọn một kênh ở danh sách bên trái hoặc tạo nhóm mới.",
            );
            return;
        };
        let t = Tokens::of(ui);
        egui::Panel::top("channel_strip")
            .frame(
                Frame::new()
                    .fill(t.muted_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .inner_margin(Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&team.name)
                            .font(font_medium(ds::TEXT_SMALL))
                            .color(t.muted_fg),
                    );
                    ui.label(RichText::new("›").color(t.muted_fg));
                    ui.label(
                        RichText::new(format!("# {}", channel.name))
                            .font(font_bold(ds::TEXT_SMALL))
                            .color(t.heading),
                    );
                    if channel.private {
                        ui.label(
                            RichText::new("Riêng tư")
                                .font(font_regular(ds::TEXT_BADGE))
                                .color(t.info_fg),
                        );
                    }
                });
            });
        let me = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();
        let role = team.role_of(&me);
        self.channel_body(ui, &channel.id, role);
    }

    fn members_panel(&mut self, ui: &mut Ui, team_id: &str) {
        let t = Tokens::of(ui);
        let Some(team) = self.teams.team(team_id).cloned() else {
            self.teams.members_of = None;
            return;
        };
        let me = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();
        let i_own = team.role_of(&me) == Some(TeamRole::Owner);
        let owners = team
            .members
            .iter()
            .filter(|m| m.role == TeamRole::Owner)
            .count();
        let statuses: std::collections::HashMap<String, vietmeet_client::v1::PresenceStatus> = team
            .members
            .iter()
            .filter_map(|m| {
                self.presence_of(&m.user.id)
                    .map(|p| (m.user.id.clone(), p.status))
            })
            .collect();
        if i_own
            && self.team_people.last_queried.as_deref() != Some(self.team_people.query.as_str())
        {
            let q = self.team_people.query.clone();
            self.team_people.last_queried = Some(q.clone());
            self.search_team_people(q);
        }
        let mut action: Option<MemberAction> = None;
        egui::ScrollArea::vertical()
            .id_salt("team_members_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::same(ds::PAD_COMPACT as i8))
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(720.0));
                        ui.horizontal(|ui| {
                            if secondary_button(ui, "Quay lại", 100.0).clicked() {
                                action = Some(MemberAction::Back);
                            }
                            ui.label(
                                RichText::new(format!("Thành viên của {}", team.name))
                                    .font(font_bold(ds::TEXT_H2))
                                    .color(t.heading),
                            );
                        });
                        if let Some(error) = self.team_dialog.error {
                            ui.add_space(8.0);
                            banner(ui, Tone::Error, error);
                        }
                        ui.add_space(ds::GAP_COMPACT);
                        for m in &team.members {
                            let is_me = m.user.id == me;
                            ui.horizontal(|ui| {
                                let avatar = person_avatar(ui, &m.user.display_name);
                                if let Some(status) = statuses.get(&m.user.id) {
                                    crate::views::presence::presence_dot(
                                        ui,
                                        avatar.right_bottom() - vec2(5.0, 5.0),
                                        *status,
                                    );
                                }
                                ui.vertical(|ui| {
                                    let you = if is_me { " (bạn)" } else { "" };
                                    ui.label(
                                        RichText::new(format!("{}{you}", m.user.display_name))
                                            .font(font_medium(ds::TEXT_SMALL))
                                            .color(t.heading),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {}",
                                            m.user.email,
                                            m.role.label()
                                        ))
                                        .font(font_regular(ds::TEXT_BADGE))
                                        .color(t.muted_fg),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if i_own || is_me {
                                        let label = if is_me { "Rời nhóm" } else { "Xóa" };
                                        if secondary_button(ui, label, 90.0).clicked() {
                                            action = Some(MemberAction::Remove(m.user.id.clone()));
                                        }
                                    }
                                    if show_role_button(i_own, is_me, m.role, owners) {
                                        let (label, to) = match m.role {
                                            TeamRole::Owner => {
                                                ("Đặt làm thành viên", TeamRole::Member)
                                            }
                                            TeamRole::Member => {
                                                ("Đặt làm chủ nhóm", TeamRole::Owner)
                                            }
                                        };
                                        if secondary_button(ui, label, 160.0).clicked() {
                                            action =
                                                Some(MemberAction::SetRole(m.user.id.clone(), to));
                                        }
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                        if !i_own {
                            ui.add_space(ds::GAP_COMPACT);
                            ui.label(
                                RichText::new("Chỉ chủ nhóm mới thêm hoặc xóa được thành viên.")
                                    .font(font_regular(ds::TEXT_SMALL))
                                    .color(t.muted_fg),
                            );
                            return;
                        }
                        ui.add_space(ds::GAP);
                        ui.separator();
                        ui.add_space(ds::GAP_COMPACT);
                        ui.label(
                            RichText::new("Thêm thành viên")
                                .font(font_bold(ds::TEXT_LABEL))
                                .color(t.heading),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.team_people.query)
                                .hint_text(
                                    RichText::new("Tìm theo tên hoặc email…").color(t.muted_fg),
                                )
                                .margin(Margin::symmetric(12, 10))
                                .desired_width(360.0)
                                .min_size(vec2(360.0, ds::TAP_TARGET)),
                        );
                        ui.add_space(6.0);
                        let candidates: Vec<&User> = self
                            .team_people
                            .results
                            .iter()
                            .filter(|u| team.role_of(&u.id).is_none())
                            .collect();
                        if candidates.is_empty() && !self.team_people.loading {
                            ui.label(
                                RichText::new("Không có người phù hợp để thêm.").color(t.muted_fg),
                            );
                        }
                        for u in candidates {
                            ui.horizontal(|ui| {
                                person_avatar(ui, &u.display_name);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&u.display_name)
                                            .font(font_medium(ds::TEXT_SMALL))
                                            .color(t.heading),
                                    );
                                    ui.label(
                                        RichText::new(&u.email)
                                            .font(font_regular(ds::TEXT_BADGE))
                                            .color(t.muted_fg),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let label = format!("Thêm {}", u.display_name);
                                    if secondary_button(ui, &label, 200.0).clicked() {
                                        action = Some(MemberAction::Add(u.clone()));
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });
        match action {
            Some(MemberAction::Back) => self.teams.members_of = None,
            Some(MemberAction::SetRole(user, role)) => {
                self.team_dialog.error = None;
                let id = team.id.clone();
                self.teams_mutate(move |api, token| async move {
                    api.set_role(&token, &id, &user, role).await?;
                    Ok(None)
                });
            }
            Some(MemberAction::Remove(user)) => {
                self.team_dialog.error = None;
                let id = team.id.clone();
                self.teams_mutate(move |api, token| async move {
                    api.remove_member(&token, &id, &user).await?;
                    Ok(None)
                });
            }
            Some(MemberAction::Add(user)) => {
                self.team_dialog.error = None;
                let id = team.id.clone();
                self.teams_mutate(move |api, token| async move {
                    api.add_member(&token, &id, &user.id, TeamRole::Member)
                        .await?;
                    Ok(None)
                });
            }
            None => {}
        }
    }

    /// Create team / create channel dialog.
    pub(crate) fn team_dialog_window(&mut self, ui: &mut Ui) {
        let kind = self.team_dialog.kind.clone();
        if kind == TeamDialogKind::Closed {
            return;
        }
        let t = Tokens::of(ui);
        let me = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();
        let team = match &kind {
            TeamDialogKind::NewChannel(id) => self.teams.team(id).cloned(),
            _ => None,
        };
        let title = match kind {
            TeamDialogKind::NewTeam => "Tạo nhóm",
            _ => "Kênh mới",
        };
        let mut close = false;
        let mut submit = false;
        let width = 420.0;
        egui::Window::new(title)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_LG)
                    .inner_margin(Margin::same(ds::PAD_COMPACT as i8)),
            )
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(font_bold(ds::TEXT_H2))
                            .color(t.heading),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, "Đóng").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                let (label, example) = if matches!(kind, TeamDialogKind::NewTeam) {
                    ("Tên nhóm", "Ví dụ: Dự án Sen")
                } else {
                    ("Tên kênh", "Ví dụ: Báo cáo tuần")
                };
                ui.label(
                    RichText::new(label)
                        .font(font_medium(ds::TEXT_SMALL))
                        .color(t.heading),
                );
                let name = ui.add(
                    egui::TextEdit::singleline(&mut self.team_dialog.name)
                        .hint_text(RichText::new(example).color(t.muted_fg))
                        .margin(Margin::symmetric(12, 10))
                        .desired_width(width - 24.0)
                        .min_size(vec2(width, ds::TAP_TARGET)),
                );
                if name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                ui.add_space(8.0);
                match &kind {
                    TeamDialogKind::NewTeam => {
                        ui.label(
                            RichText::new("Mô tả (tuỳ chọn)")
                                .font(font_medium(ds::TEXT_SMALL))
                                .color(t.heading),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.team_dialog.description)
                                .margin(Margin::symmetric(12, 10))
                                .desired_width(width - 24.0)
                                .min_size(vec2(width, ds::TAP_TARGET)),
                        );
                    }
                    _ => {
                        ui.checkbox(&mut self.team_dialog.private, "Kênh riêng tư");
                        ui.label(
                            RichText::new(if self.team_dialog.private {
                                "Chỉ những người được chọn bên dưới nhìn thấy kênh."
                            } else {
                                "Mọi thành viên của nhóm đều thấy và tham gia kênh."
                            })
                            .font(font_regular(ds::TEXT_BADGE))
                            .color(t.muted_fg),
                        );
                        if self.team_dialog.private
                            && let Some(team) = &team
                        {
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt("team_dialog_people")
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    for m in team.members.iter().filter(|m| m.user.id != me) {
                                        let mut on = self.team_dialog.selected.contains(&m.user.id);
                                        if ui.checkbox(&mut on, &m.user.display_name).changed() {
                                            if on {
                                                self.team_dialog.selected.push(m.user.id.clone());
                                            } else {
                                                self.team_dialog
                                                    .selected
                                                    .retain(|id| *id != m.user.id);
                                            }
                                        }
                                    }
                                });
                        }
                    }
                }
                if let Some(error) = self.team_dialog.error {
                    ui.add_space(8.0);
                    banner(ui, Tone::Error, error);
                }
                ui.add_space(12.0);
                let can_submit = !self.team_dialog.name.trim().is_empty() && !self.team_dialog.busy;
                ui.horizontal(|ui| {
                    let half = (width - 8.0) / 2.0;
                    if secondary_button(ui, "Hủy", half).clicked() {
                        close = true;
                    }
                    ui.add_enabled_ui(can_submit, |ui| {
                        let go = if matches!(kind, TeamDialogKind::NewTeam) {
                            "Tạo nhóm"
                        } else {
                            "Tạo kênh"
                        };
                        if primary_button(ui, go, half).clicked() {
                            submit = true;
                        }
                    });
                });
            });
        if close {
            self.team_dialog.close();
        } else if submit && !self.team_dialog.name.trim().is_empty() && !self.team_dialog.busy {
            self.submit_team_dialog(kind);
        }
    }

    fn submit_team_dialog(&mut self, kind: TeamDialogKind) {
        self.team_dialog.error = None;
        let name = self.team_dialog.name.clone();
        match kind {
            TeamDialogKind::NewTeam => {
                let description = self.team_dialog.description.clone();
                self.teams_mutate(move |api, token| async move {
                    let team = api.create_team(&token, &name, Some(&description)).await?;
                    Ok(Some((team.id, None)))
                });
            }
            TeamDialogKind::NewChannel(team_id) => {
                let private = self.team_dialog.private;
                let members = self.team_dialog.selected.clone();
                self.teams_mutate(move |api, token| async move {
                    let c = api
                        .create_channel(&token, &team_id, &name, private, members)
                        .await?;
                    Ok(Some((team_id, Some(c.id))))
                });
            }
            TeamDialogKind::Closed => {}
        }
    }
}

fn person_avatar(ui: &mut Ui, name: &str) -> egui::Rect {
    let t = Tokens::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 17.0, t.primary_strong);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(name),
        font_bold(12.0),
        t.on_primary,
    );
    rect
}

fn chevron(ui: &Ui, center: egui::Pos2, open: bool, color: Color32) {
    let pts = if open {
        vec![
            pos2(center.x - 4.5, center.y - 2.5),
            pos2(center.x + 4.5, center.y - 2.5),
            pos2(center.x, center.y + 3.0),
        ]
    } else {
        vec![
            pos2(center.x - 2.5, center.y - 4.5),
            pos2(center.x - 2.5, center.y + 4.5),
            pos2(center.x + 3.0, center.y),
        ]
    };
    ui.painter()
        .add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn team_row(ui: &mut Ui, team: &Team, open: bool, role: Option<TeamRole>) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let label = format!(
        "{}, {}",
        team.name,
        if open { "đang mở" } else { "đang đóng" }
    );
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &label));
    if response.hovered() {
        ui.painter().rect_filled(rect, ds::RADIUS_SM, t.muted_bg);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS_SM,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }
    chevron(
        ui,
        pos2(rect.left() + 12.0, rect.center().y),
        open,
        t.muted_fg,
    );
    let center = pos2(rect.left() + 40.0, rect.center().y);
    ui.painter().rect_filled(
        Rect::from_center_size(center, vec2(32.0, 32.0)),
        ds::RADIUS_SM,
        t.primary_strong,
    );
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        initials(&team.name),
        font_bold(12.0),
        t.on_primary,
    );
    let left = rect.left() + 64.0;
    let width = (rect.right() - left - 8.0).max(40.0);
    let g = elided(ui, &team.name, font_bold(ds::TEXT_SMALL), t.heading, width);
    ui.painter()
        .galley(pos2(left, rect.top() + 8.0), g, t.heading);
    let sub = format!(
        "{} thành viên{}",
        team.members.len(),
        role.map(|r| format!(" · {}", r.label()))
            .unwrap_or_default()
    );
    let g = elided(ui, &sub, font_regular(ds::TEXT_BADGE), t.muted_fg, width);
    ui.painter()
        .galley(pos2(left, rect.top() + 29.0), g, t.muted_fg);
    response
}

fn channel_row(ui: &mut Ui, channel: &Channel, selected: bool) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let label = if channel.private {
        format!("Kênh {}, riêng tư", channel.name)
    } else {
        format!("Kênh {}", channel.name)
    };
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &label));
    let fill = if selected {
        t.info_bg
    } else if response.hovered() {
        t.muted_bg
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, ds::RADIUS_SM, fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS_SM,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }
    let fg = if selected { t.primary_strong } else { t.fg };
    let left = rect.left() + 40.0;
    let tag_w = if channel.private { 64.0 } else { 0.0 };
    let width = (rect.right() - left - 8.0 - tag_w).max(40.0);
    let g = elided(
        ui,
        &format!("# {}", channel.name),
        font_medium(ds::TEXT_SMALL),
        fg,
        width,
    );
    let pos = pos2(left, rect.center().y - g.size().y / 2.0);
    ui.painter().galley(pos, g, fg);
    if channel.private {
        ui.painter().text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            "Riêng tư",
            font_regular(ds::TEXT_BADGE),
            t.muted_fg,
        );
    }
    response
}

/// The role button of a member row. An owner cannot demote themself while they are the only
/// owner: the server refuses it (`last_owner`), so the button is not offered.
fn show_role_button(i_own: bool, is_me: bool, role: TeamRole, owners: usize) -> bool {
    i_own && !(is_me && role == TeamRole::Owner && owners <= 1)
}

#[cfg(test)]
mod role_button_tests {
    use super::*;

    #[test]
    fn sole_owner_cannot_demote_themself() {
        assert!(!show_role_button(true, true, TeamRole::Owner, 1));
        assert!(show_role_button(true, true, TeamRole::Owner, 2));
        assert!(show_role_button(true, false, TeamRole::Owner, 1));
        assert!(show_role_button(true, false, TeamRole::Member, 1));
        assert!(!show_role_button(false, false, TeamRole::Member, 1));
    }
}
