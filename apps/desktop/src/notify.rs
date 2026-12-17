//! Operating system notifications (M15, spec `presence-notifications`).
//!
//! What to show is decided by [`allowed`]; how it is shown sits behind [`Notifier`] so the
//! headless tests can record notices instead of talking to the desktop.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use vietmeet_client::v1::PresenceStatus;

/// Where a click on the notification should lead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Conversation(String),
    Calls,
    /// Lịch (a meeting is starting).
    Calendar,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub target: Target,
}

/// Whether a notice for this situation is shown.
///
/// Nothing is shown while the window has focus or while the user's status is Do not disturb.
/// A muted chat or channel stays silent unless the message mentions the user.
pub fn allowed(focused: bool, status: PresenceStatus, muted: bool, mention: bool) -> bool {
    !focused && status != PresenceStatus::Dnd && (!muted || mention)
}

pub trait Notifier: Send + Sync {
    /// Show the notice. A click later arrives as its [`Target`] through the click channel.
    fn show(&self, notice: Notice);
}

/// The system notification centre (D-Bus on Linux, Notification Center on macOS, toasts on
/// Windows). Only Linux reports clicks back; elsewhere the notice appears but opens nothing.
pub struct OsNotifier {
    clicks: Sender<Target>,
}

impl OsNotifier {
    pub fn new() -> (Self, Receiver<Target>) {
        let (clicks, receiver) = channel();
        (Self { clicks }, receiver)
    }
}

impl Notifier for OsNotifier {
    fn show(&self, notice: Notice) {
        let clicks = self.clicks.clone();
        // `show` can block on the notification service; keep it off the UI thread.
        std::thread::spawn(move || {
            let mut n = notify_rust::Notification::new();
            n.summary(&notice.title).body(&notice.body);
            #[cfg(all(unix, not(target_os = "macos")))]
            n.action("default", "Mở");
            match n.show() {
                Ok(_handle) => {
                    #[cfg(all(unix, not(target_os = "macos")))]
                    _handle.wait_for_action(|action| {
                        if action == "default" {
                            let _ = clicks.send(notice.target.clone());
                        }
                    });
                    #[cfg(not(all(unix, not(target_os = "macos"))))]
                    let _ = clicks;
                }
                Err(e) => log::warn!("could not show a notification: {e}"),
            }
        });
    }
}

/// Records notices instead of showing them (tests).
#[derive(Default, Clone)]
pub struct RecordingNotifier {
    pub shown: Arc<Mutex<Vec<Notice>>>,
}

impl Notifier for RecordingNotifier {
    fn show(&self, notice: Notice) {
        self.shown.lock().unwrap().push(notice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PresenceStatus::*;

    #[test]
    fn a_focused_window_gets_no_notice() {
        assert!(!allowed(true, Available, false, false));
        assert!(!allowed(true, Available, false, true));
    }

    #[test]
    fn do_not_disturb_silences_everything() {
        assert!(!allowed(false, Dnd, false, false));
        assert!(!allowed(false, Dnd, false, true));
        assert!(!allowed(false, Dnd, true, true));
    }

    #[test]
    fn other_statuses_get_notices() {
        for status in [Available, Busy, Away] {
            assert!(allowed(false, status, false, false), "{status:?}");
        }
    }

    #[test]
    fn a_muted_chat_is_silent_except_for_mentions() {
        assert!(!allowed(false, Available, true, false));
        assert!(allowed(false, Available, true, true));
    }
}
