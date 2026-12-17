//! Organisation policies page (M17, spec `admin-policies`): shown in Cài đặt to administrators.
//! The F-Eco lifecycle webhooks have no screen; they are server-side.
use eframe::egui::{self, RichText, Ui};
use vietmeet_client::v1::{LobbyMode, MAX_FILE_MB, MAX_QUOTA_GB, Policies, codes};

use crate::app::{App, Msg};
use crate::fonts::{font_bold, font_regular};
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, banner, primary_button};

pub enum AdminMsg {
    Loaded(Result<Policies, vietmeet_client::ApiError>),
    Saved(Result<Policies, vietmeet_client::ApiError>),
}

pub fn lobby_label(mode: LobbyMode) -> &'static str {
    match mode {
        LobbyMode::Everyone => "Mọi người chờ ở phòng chờ",
        LobbyMode::InviteesBypass => "Người được mời vào thẳng, người khác chờ",
        LobbyMode::OrgBypass => "Mọi người trong tổ chức vào thẳng",
    }
}

/// The form as typed: the numbers stay text so a wrong value can be shown and fixed.
#[derive(Clone, Debug, PartialEq)]
pub struct PolicyForm {
    pub lobby: LobbyMode,
    pub recording: bool,
    pub max_file_mb: String,
    pub quota_gb: String,
}

impl From<Policies> for PolicyForm {
    fn from(p: Policies) -> Self {
        Self {
            lobby: p.lobby_default,
            recording: p.recording_allowed,
            max_file_mb: p.max_file_mb.to_string(),
            quota_gb: format!("{}", p.quota_gb),
        }
    }
}

/// What is wrong with each number, if anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldErrors {
    pub max_file_mb: Option<String>,
    pub quota_gb: Option<String>,
}

impl PolicyForm {
    /// The policies to save, or the errors to show; nothing is sent while there are errors.
    pub fn check(&self) -> Result<Policies, FieldErrors> {
        let mut errors = FieldErrors::default();
        let file = match self.max_file_mb.trim().parse::<i64>() {
            Ok(n) if (1..=i64::from(MAX_FILE_MB)).contains(&n) => Some(n as u32),
            Ok(_) => {
                errors.max_file_mb = Some(format!("Nhập số từ 1 đến {MAX_FILE_MB} MB."));
                None
            }
            Err(_) => {
                errors.max_file_mb = Some("Nhập một số nguyên (MB).".into());
                None
            }
        };
        let quota = match self.quota_gb.trim().replace(',', ".").parse::<f64>() {
            Ok(n) if n.is_finite() && (0.0..=MAX_QUOTA_GB).contains(&n) => Some(n),
            Ok(n) if n < 0.0 => {
                errors.quota_gb = Some("Dung lượng không được âm.".into());
                None
            }
            Ok(_) => {
                errors.quota_gb = Some(format!("Nhập số từ 0 đến {MAX_QUOTA_GB} GB."));
                None
            }
            Err(_) => {
                errors.quota_gb = Some("Nhập một số (GB).".into());
                None
            }
        };
        match (file, quota) {
            (Some(max_file_mb), Some(quota_gb)) => Ok(Policies {
                lobby_default: self.lobby,
                recording_allowed: self.recording,
                max_file_mb,
                quota_gb,
            }),
            _ => Err(errors),
        }
    }
}

#[derive(Default)]
pub struct AdminState {
    /// Last values the server confirmed.
    pub saved: Option<Policies>,
    pub form: Option<PolicyForm>,
    pub errors: FieldErrors,
    pub loading: bool,
    pub requested: bool,
    pub saving: bool,
    pub notice: Option<(Tone, String)>,
}

impl AdminState {
    pub fn dirty(&self) -> bool {
        match (&self.saved, &self.form) {
            (Some(saved), Some(form)) => *form != PolicyForm::from(*saved),
            _ => false,
        }
    }
}

impl App {
    pub fn is_admin(&self) -> bool {
        self.auth.as_ref().is_some_and(|a| a.user.is_admin)
    }

    pub fn load_policies(&mut self) {
        if self.admin.loading {
            return;
        }
        self.admin.loading = true;
        self.admin.requested = true;
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move { Msg::Admin(AdminMsg::Loaded(v1.policies(&token).await)) });
    }

    pub fn save_policies(&mut self) {
        let Some(form) = &self.admin.form else { return };
        if self.admin.saving {
            return;
        }
        match form.check() {
            Err(errors) => {
                self.admin.errors = errors;
                self.admin.notice = None;
            }
            Ok(policies) => {
                self.admin.errors = FieldErrors::default();
                self.admin.saving = true;
                self.admin.notice = None;
                let (v1, token) = (self.v1_client(), self.token());
                self.spawn(async move {
                    Msg::Admin(AdminMsg::Saved(v1.set_policies(&token, policies).await))
                });
            }
        }
    }

    pub(crate) fn apply_admin_msg(&mut self, msg: AdminMsg) {
        match msg {
            AdminMsg::Loaded(result) => {
                self.admin.loading = false;
                match result {
                    Ok(p) => {
                        self.admin.saved = Some(p);
                        self.admin.form = Some(p.into());
                    }
                    Err(e) => self.admin.notice = Some((Tone::Warn, admin_error(&e.code))),
                }
            }
            AdminMsg::Saved(result) => {
                self.admin.saving = false;
                match result {
                    Ok(p) => {
                        self.admin.saved = Some(p);
                        self.admin.form = Some(p.into());
                        self.admin.notice = Some((Tone::Info, "Đã lưu chính sách.".into()));
                    }
                    Err(e) => self.admin.notice = Some((Tone::Warn, admin_error(&e.code))),
                }
            }
        }
    }

    /// The "Quản trị tổ chức" block of Cài đặt.
    pub(crate) fn admin_section(&mut self, ui: &mut Ui) {
        if !self.is_admin() {
            return;
        }
        if !self.admin.requested {
            self.load_policies();
        }
        let t = Tokens::of(ui);
        ui.add_space(ds::GAP);
        ui.separator();
        ui.add_space(ds::GAP_COMPACT);
        ui.label(
            RichText::new("Quản trị tổ chức")
                .font(font_bold(ds::TEXT_LABEL))
                .color(t.heading),
        );
        ui.label(
            RichText::new(
                "Áp dụng cho cuộc họp và tệp tạo sau khi lưu; dữ liệu đã có được giữ nguyên.",
            )
            .font(font_regular(ds::TEXT_SMALL))
            .color(t.muted_fg),
        );
        if let Some((tone, text)) = &self.admin.notice {
            ui.add_space(4.0);
            banner(ui, *tone, text);
        }
        let Some(form) = &mut self.admin.form else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Đang tải chính sách…");
            });
            return;
        };
        ui.add_space(ds::GAP_COMPACT);
        ui.label("Phòng chờ mặc định cho cuộc họp mới");
        for mode in [
            LobbyMode::Everyone,
            LobbyMode::InviteesBypass,
            LobbyMode::OrgBypass,
        ] {
            ui.radio_value(&mut form.lobby, mode, lobby_label(mode));
        }
        ui.add_space(ds::GAP_COMPACT);
        ui.checkbox(&mut form.recording, "Cho phép ghi hình cuộc họp");
        ui.add_space(ds::GAP_COMPACT);
        number_field(
            ui,
            "Dung lượng tệp tối đa (MB)",
            &mut form.max_file_mb,
            self.admin.errors.max_file_mb.as_deref(),
        );
        number_field(
            ui,
            "Dung lượng lưu trữ của tổ chức (GB)",
            &mut form.quota_gb,
            self.admin.errors.quota_gb.as_deref(),
        );
        ui.add_space(ds::GAP_COMPACT);
        let enabled = self.admin.dirty() && !self.admin.saving;
        let save = ui.add_enabled_ui(enabled, |ui| primary_button(ui, "Lưu chính sách", 260.0));
        if save.inner.clicked() {
            self.save_policies();
        }
    }
}

fn number_field(ui: &mut Ui, label: &str, value: &mut String, error: Option<&str>) {
    ui.horizontal(|ui| {
        let caption = ui.label(label);
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(80.0)
                .hint_text("0"),
        )
        .labelled_by(caption.id);
    });
    if let Some(error) = error {
        banner(ui, Tone::Error, error);
    }
}

fn admin_error(code: &str) -> String {
    match code {
        codes::FORBIDDEN => "Chỉ quản trị viên tổ chức được đổi chính sách.".into(),
        codes::INVALID_REQUEST => "Giá trị không hợp lệ; chính sách chưa được lưu.".into(),
        _ => "Không kết nối được máy chủ. Hãy thử lại.".into(),
    }
}
