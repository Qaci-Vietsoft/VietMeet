//! Composer limit and the IME guard of the chat composers.
use eframe::egui::{Event, ImeEvent};

/// Composer limit in characters; stays within the server's 16 KiB per message.
pub const MAX_CHARS: usize = 4000;

/// Keeps IME composition apart from committed text: an Enter that only confirms
/// a composition (Vietnamese Telex/VNI) must not send the message.
#[derive(Default)]
pub struct ImeGuard {
    composing: bool,
}

impl ImeGuard {
    /// Feed this frame's input events; true if Enter or Send may submit now.
    pub fn may_send(&mut self, events: &[Event]) -> bool {
        let mut committed = false;
        for event in events {
            match event {
                Event::Ime(ImeEvent::Preedit { text, .. }) => self.composing = !text.is_empty(),
                Event::Ime(ImeEvent::Commit(text)) => {
                    committed |= self.composing || !text.is_empty();
                    self.composing = false;
                }
                // Losing focus ends any composition.
                Event::WindowFocused(false) => self.composing = false,
                _ => {}
            }
        }
        !self.composing && !committed
    }

    pub fn reset(&mut self) {
        self.composing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preedit(text: &str) -> Event {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    }

    #[test]
    fn enter_that_confirms_a_composition_does_not_send() {
        let mut guard = ImeGuard::default();
        assert!(guard.may_send(&[]));
        assert!(!guard.may_send(&[preedit("Tiê")]));
        assert!(!guard.may_send(&[]), "still composing on a later frame");
        assert!(!guard.may_send(&[preedit(""), Event::Ime(ImeEvent::Commit("Tiếng".into()))]));
        assert!(guard.may_send(&[]), "the next Enter sends");
    }

    #[test]
    fn stray_empty_ime_events_do_not_block_sending() {
        let mut guard = ImeGuard::default();
        assert!(guard.may_send(&[preedit(""), Event::Ime(ImeEvent::Commit(String::new()))]));
    }
}
