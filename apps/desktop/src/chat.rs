//! Room chat on top of [`MeetingClient`], and the IME guard for its composer.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{Event, ImeEvent};
use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};
use vietmeet_client::{ClientEvent, MeetingClient, Message, ServerEvent};

use crate::media::session::Repaint;

/// Composer limit in characters; stays within the server's 16 KiB per message.
pub const MAX_CHARS: usize = 4000;

#[derive(Default, Clone)]
pub struct ChatView {
    /// Committed messages in ascending `seq` order.
    pub messages: Vec<Message>,
    /// `(client_id, text)` sent but not yet echoed back.
    pub pending: Vec<(String, String)>,
    /// The meeting server answers. False shows the reconnecting notice.
    pub online: bool,
    pub error: Option<&'static str>,
}

/// Merge a delivered message; returns false for one already shown.
pub fn apply(view: &mut ChatView, me: &str, message: Message) -> bool {
    if message.participant_id == me {
        view.pending.retain(|(id, _)| *id != message.client_id);
    }
    if view.messages.last().is_some_and(|m| message.seq <= m.seq) {
        return false;
    }
    view.messages.push(message);
    true
}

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

pub struct ChatSession {
    view: Arc<Mutex<ChatView>>,
    outbox: mpsc::UnboundedSender<(String, String)>,
    tasks: [JoinHandle<()>; 2],
    next_id: AtomicU64,
}

impl Drop for ChatSession {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl ChatSession {
    pub fn start(
        runtime: &Handle,
        client: Arc<dyn MeetingClient>,
        code: String,
        token: String,
        me: String,
        repaint: Repaint,
    ) -> Self {
        let view = Arc::new(Mutex::new(ChatView {
            online: true,
            ..Default::default()
        }));
        let (outbox, queued) = mpsc::unbounded_channel();
        let follow = runtime.spawn(follow(
            client.clone(),
            code.clone(),
            token,
            me,
            view.clone(),
            queued,
            repaint.clone(),
        ));
        let health = runtime.spawn(health(client, code, view.clone(), repaint));
        Self {
            view,
            outbox,
            tasks: [follow, health],
            next_id: AtomicU64::new(1),
        }
    }

    pub fn view(&self) -> ChatView {
        self.view.lock().unwrap().clone()
    }

    pub fn send(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let id = format!("{nanos}-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        self.view
            .lock()
            .unwrap()
            .pending
            .push((id.clone(), text.to_owned()));
        let _ = self.outbox.send((id, text.to_owned()));
    }
}

/// The transport reconnects silently, so ask the server now and then in order to
/// show the user when it is unreachable.
async fn health(
    client: Arc<dyn MeetingClient>,
    code: String,
    view: Arc<Mutex<ChatView>>,
    repaint: Repaint,
) {
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let online = client.get(&code).await.is_ok();
        let changed = std::mem::replace(&mut view.lock().unwrap().online, online) != online;
        if changed {
            repaint();
        }
    }
}

async fn follow(
    client: Arc<dyn MeetingClient>,
    code: String,
    token: String,
    me: String,
    view: Arc<Mutex<ChatView>>,
    mut queued: mpsc::UnboundedReceiver<(String, String)>,
    repaint: Repaint,
) {
    let mut delay = Duration::from_millis(500);
    loop {
        let after = view.lock().unwrap().messages.last().map_or(0, |m| m.seq);
        match client.chat(&code, &token, after).await {
            Ok(mut chat) => {
                delay = Duration::from_millis(500);
                // A retry keeps its client_id, so the server stores it once.
                let mut unsent: std::collections::VecDeque<_> =
                    view.lock().unwrap().pending.iter().cloned().collect();
                while queued.try_recv().is_ok() {}
                loop {
                    tokio::select! {
                        event = chat.incoming.recv() => {
                            match event {
                                Some(ServerEvent::Message { message }) => {
                                    log::info!("chat seq {} from {}: {}", message.seq, message.display_name, message.text);
                                    apply(&mut view.lock().unwrap(), &me, message);
                                }
                                Some(ServerEvent::Error { code }) => {
                                    log::warn!("chat error: {code}");
                                    let mut view = view.lock().unwrap();
                                    view.error = Some("Không gửi được một tin nhắn.");
                                }
                                None => break,
                            }
                            repaint();
                        }
                        message = queued.recv() => match message {
                            Some(message) => unsent.push_back(message),
                            None => return,
                        },
                        permit = chat.outgoing.reserve(), if !unsent.is_empty() => {
                            let Ok(permit) = permit else { break };
                            if let Some((client_id, text)) = unsent.pop_front() {
                                permit.send(ClientEvent::Send { client_id, text });
                            }
                        }
                    }
                }
            }
            Err(e) if e.code == "invalid_token" || e.code == "room_not_found" => {
                view.lock().unwrap().error =
                    Some("Phiên trò chuyện đã hết hạn. Hãy rời phòng và tham gia lại.");
                repaint();
                return;
            }
            Err(e) => log::warn!("chat connection failed: {}", e.code),
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(seq: u64, participant: &str, client_id: &str) -> Message {
        Message {
            seq,
            client_id: client_id.into(),
            participant_id: participant.into(),
            display_name: participant.into(),
            text: "Tiếng Việt".into(),
        }
    }

    #[test]
    fn duplicates_are_dropped_and_own_echo_clears_pending() {
        let mut view = ChatView::default();
        view.pending.push(("a".into(), "Tiếng Việt".into()));
        assert!(apply(&mut view, "me", message(1, "other", "a")));
        assert_eq!(view.pending.len(), 1, "another sender's id is not ours");
        assert!(apply(&mut view, "me", message(2, "me", "a")));
        assert!(view.pending.is_empty());
        assert!(!apply(&mut view, "me", message(2, "me", "a")));
        assert_eq!(view.messages.len(), 2);
    }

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

    #[tokio::test]
    async fn sends_in_order_through_the_fake_client() {
        let repaint: Repaint = Arc::new(|| {});
        let chat = ChatSession::start(
            &Handle::current(),
            Arc::new(vietmeet_client::FakeClient),
            "demo-room".into(),
            "preview".into(),
            "preview".into(),
            repaint,
        );
        chat.send("Một");
        chat.send("  ");
        chat.send("Hai");
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if chat.view().messages.len() == 3 {
                break;
            }
        }
        let view = chat.view();
        let texts: Vec<_> = view.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["Xin chào!", "Một", "Hai"]);
        assert!(view.pending.is_empty());
    }
}
