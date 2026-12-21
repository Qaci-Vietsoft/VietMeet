pub(crate) mod account;
#[cfg(test)]
mod account_tests;
mod activity;
pub(crate) mod admin;
#[cfg(test)]
mod admin_tests;
pub(crate) mod calendar;
pub(crate) mod calls;
#[cfg(test)]
mod calls_tests;
pub(crate) mod chat_panel;
mod conversation;
pub(crate) mod devices;
pub(crate) mod file_detail;
pub(crate) mod files;
mod meeting;
pub(crate) mod new_chat;
mod people;
pub(crate) mod posts;
mod prejoin;
pub(crate) mod presence;
#[cfg(test)]
mod presence_tests;
pub(crate) mod record;
mod search;
pub(crate) mod shell;
#[cfg(test)]
mod shell_tests;
mod signin;
pub(crate) mod teams;
#[cfg(test)]
mod ui_fixes_tests;

use eframe::egui::{self, Sense, Ui, vec2};

use crate::app::App;
use crate::fonts::font_bold;
use crate::icons::{self, Icon};
use crate::theme::{Tokens, ds};
use crate::widgets::icon_button;

impl App {
    fn brand(&self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        icons::paint_logo(ui.painter(), rect);
        ui.label(
            egui::RichText::new("VietMeet")
                .font(font_bold(ds::TEXT_H3))
                .color(t.heading),
        );
    }

    fn theme_toggle(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        let (icon, label) = if dark {
            (Icon::Sun, "Chuyển sang giao diện sáng")
        } else {
            (Icon::Moon, "Chuyển sang giao diện tối")
        };
        if icon_button(ui, icon, label).clicked() {
            self.set_dark(ui.ctx(), !dark);
        }
    }
}
