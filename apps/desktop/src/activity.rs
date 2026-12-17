//! Activity feed state (M5): the items loaded from `GET /activity`, the unread count behind
//! the app-bar badge, and the client-side filter chips (design.md §3.6).
use vietmeet_client::v1::{ActivityFilter, ActivityItem, ActivityKind};

/// Items requested per page.
pub const PAGE_SIZE: u32 = 50;

/// Filter chips in display order, with their Vietnamese labels.
pub const FILTERS: [(ActivityFilter, &str); 6] = [
    (ActivityFilter::All, "Tất cả"),
    (ActivityFilter::Unread, "Chưa đọc"),
    (ActivityFilter::Mentions, "Nhắc đến tôi"),
    (ActivityFilter::Replies, "Phản hồi"),
    (ActivityFilter::Reactions, "Cảm xúc"),
    (ActivityFilter::MissedCalls, "Cuộc gọi nhỡ"),
];

/// Whether `item` shows under `filter`.
pub fn matches(filter: ActivityFilter, item: &ActivityItem) -> bool {
    match filter {
        ActivityFilter::All => true,
        ActivityFilter::Unread => !item.read,
        ActivityFilter::Mentions => item.kind == ActivityKind::Mention,
        ActivityFilter::Replies => item.kind == ActivityKind::Reply,
        ActivityFilter::Reactions => item.kind == ActivityKind::Reaction,
        ActivityFilter::MissedCalls => item.kind == ActivityKind::MissedCall,
    }
}

/// The sentence for an item, e.g. "Linh Phạm đã nhắc đến bạn".
pub fn headline(item: &ActivityItem) -> String {
    let who = &item.actor.display_name;
    match item.kind {
        ActivityKind::Mention => format!("{who} đã nhắc đến bạn"),
        ActivityKind::Reply => format!("{who} đã trả lời tin nhắn của bạn"),
        ActivityKind::Reaction => match item.emoji.as_deref() {
            Some(e) if !e.is_empty() => format!("{who} đã bày tỏ cảm xúc {e} với tin nhắn của bạn"),
            _ => format!("{who} đã bày tỏ cảm xúc với tin nhắn của bạn"),
        },
        ActivityKind::MissedCall => format!("Cuộc gọi nhỡ từ {who}"),
        ActivityKind::FileComment => format!("{who} đã bình luận về tệp của bạn"),
        ActivityKind::MeetingInvite => format!("{who} đã mời bạn vào một cuộc họp"),
        ActivityKind::MeetingChanged => format!("{who} đã thay đổi một cuộc họp"),
    }
}

/// Time shown on a row: `HH:MM` today-agnostic short form `dd/MM HH:MM` in local time.
pub fn when(created_at: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(created_at)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%d/%m %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Default)]
pub struct ActivityState {
    /// Newest first.
    pub items: Vec<ActivityItem>,
    /// Unread count for the badge; may exceed the unread items loaded.
    pub unread: u64,
    /// The first page has arrived at least once.
    pub loaded: bool,
    /// An older page may exist.
    pub has_more: bool,
    pub loading_more: bool,
    /// The last load failed.
    pub failed: bool,
}

impl ActivityState {
    /// Replace the feed with the first page of a fresh load.
    pub fn replace(&mut self, items: Vec<ActivityItem>, unread: u64) {
        self.has_more = items.len() >= PAGE_SIZE as usize;
        self.items = items;
        self.unread = unread;
        self.loaded = true;
        self.loading_more = false;
        self.failed = false;
    }

    /// Append an older page.
    pub fn append_page(&mut self, page: Vec<ActivityItem>) {
        self.has_more = page.len() >= PAGE_SIZE as usize;
        for item in page {
            if !self.items.iter().any(|i| i.id == item.id) {
                self.items.push(item);
            }
        }
        self.loading_more = false;
    }

    /// `activity_created`: insert at the top once (a reconnect may replay it).
    pub fn apply_created(&mut self, item: ActivityItem) {
        if self.items.iter().any(|i| i.id == item.id) {
            return;
        }
        if !item.read {
            self.unread += 1;
        }
        self.items.insert(0, item);
    }

    /// Mark one item read; true when it was unread.
    pub fn mark_read(&mut self, id: &str) -> bool {
        match self.items.iter_mut().find(|i| i.id == id) {
            Some(item) if !item.read => {
                item.read = true;
                self.unread = self.unread.saturating_sub(1);
                true
            }
            Some(_) => false,
            // Not loaded here (older page): the count still drops once.
            None => {
                self.unread = self.unread.saturating_sub(1);
                false
            }
        }
    }

    pub fn mark_all_read(&mut self) {
        for item in &mut self.items {
            item.read = true;
        }
        self.unread = 0;
    }

    /// `activity_read` from the server (this or another device).
    pub fn apply_read(&mut self, ids: &[String], all: bool) {
        if all {
            self.mark_all_read();
        } else {
            for id in ids {
                self.mark_read(id);
            }
        }
    }

    pub fn visible(&self, filter: ActivityFilter) -> impl Iterator<Item = &ActivityItem> {
        self.items.iter().filter(move |i| matches(filter, i))
    }

    pub fn last_id(&self) -> Option<&str> {
        self.items.last().map(|i| i.id.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::UserRef;

    fn item(id: &str, kind: ActivityKind, read: bool) -> ActivityItem {
        ActivityItem {
            id: id.into(),
            kind,
            actor: UserRef {
                id: "u2".into(),
                display_name: "Linh Phạm".into(),
            },
            conversation_id: Some("c1".into()),
            message_id: Some(format!("m{id}")),
            file_id: None,
            call_id: None,
            meeting_code: None,
            emoji: (kind == ActivityKind::Reaction).then(|| "👍".to_owned()),
            preview: "xin chào".into(),
            read,
            created_at: "2026-12-17T08:30:00Z".into(),
        }
    }

    #[test]
    fn filters_pick_their_kinds_and_unread() {
        let mut s = ActivityState::default();
        s.replace(
            vec![
                item("1", ActivityKind::Mention, false),
                item("2", ActivityKind::Reply, true),
                item("3", ActivityKind::Reaction, false),
                item("4", ActivityKind::MissedCall, true),
            ],
            2,
        );
        let ids = |f| s.visible(f).map(|i| i.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(ActivityFilter::All), ["1", "2", "3", "4"]);
        assert_eq!(ids(ActivityFilter::Unread), ["1", "3"]);
        assert_eq!(ids(ActivityFilter::Mentions), ["1"]);
        assert_eq!(ids(ActivityFilter::Replies), ["2"]);
        assert_eq!(ids(ActivityFilter::Reactions), ["3"]);
        assert_eq!(ids(ActivityFilter::MissedCalls), ["4"]);
    }

    #[test]
    fn created_is_deduplicated_and_counts_unread() {
        let mut s = ActivityState::default();
        s.replace(vec![], 0);
        s.apply_created(item("1", ActivityKind::Mention, false));
        s.apply_created(item("1", ActivityKind::Mention, false));
        assert_eq!(s.items.len(), 1);
        assert_eq!(s.unread, 1);
    }

    #[test]
    fn read_is_idempotent_and_never_underflows() {
        let mut s = ActivityState::default();
        s.replace(vec![item("1", ActivityKind::Mention, false)], 1);
        assert!(s.mark_read("1"));
        assert!(!s.mark_read("1"));
        assert_eq!(s.unread, 0);
        s.apply_read(&["gone".into()], false);
        assert_eq!(s.unread, 0);
    }

    #[test]
    fn read_all_clears_items_and_count() {
        let mut s = ActivityState::default();
        s.replace(
            vec![
                item("1", ActivityKind::Mention, false),
                item("2", ActivityKind::Reply, false),
            ],
            5,
        );
        s.apply_read(&[], true);
        assert_eq!(s.unread, 0);
        assert!(s.items.iter().all(|i| i.read));
    }

    #[test]
    fn older_page_appends_without_duplicates() {
        let mut s = ActivityState::default();
        s.replace(vec![item("2", ActivityKind::Mention, true)], 0);
        s.append_page(vec![
            item("2", ActivityKind::Mention, true),
            item("1", ActivityKind::Reply, true),
        ]);
        assert_eq!(s.last_id(), Some("1"));
        assert_eq!(s.items.len(), 2);
        assert!(!s.has_more);
    }

    #[test]
    fn headline_names_the_actor_in_vietnamese() {
        assert_eq!(
            headline(&item("1", ActivityKind::Mention, false)),
            "Linh Phạm đã nhắc đến bạn"
        );
        assert!(headline(&item("1", ActivityKind::Reaction, false)).contains('👍'));
    }
}
