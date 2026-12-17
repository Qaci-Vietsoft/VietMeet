//! Search helpers (M4): Vietnamese-aware text folding, the FTS5 query builder and the
//! top-bar search state. Local search runs on the device store; online search goes through
//! `GET /search` (design.md §3.5).
use std::time::{Duration, Instant};

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use vietmeet_client::v1::{Message, SearchResults, User};

use crate::sync::ChatStore;

/// Shortest query in characters after trimming (same as the server).
pub const MIN_QUERY_CHARS: usize = vietmeet_client::v1::MIN_SEARCH_CHARS;
/// Wait after the last keystroke before searching.
pub const DEBOUNCE: Duration = Duration::from_millis(250);
/// Hits per group shown in the result list.
pub const GROUP_LIMIT: usize = 20;

/// Lowercase, strip diacritics and fold `đ` to `d`, so `Biên bản họp` equals `bien ban hop`.
pub fn fold(text: &str) -> String {
    text.to_lowercase()
        .replace('đ', "d")
        .nfd()
        .filter(|&c| !is_combining_mark(c))
        .collect()
}

/// Build an FTS5 `MATCH` expression from user text: every word must match as a prefix.
/// Returns `None` when the text holds no searchable word.
pub fn fts_query(text: &str) -> Option<String> {
    let folded = fold(text);
    let words: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    if words.is_empty() {
        None
    } else {
        Some(words.join(" "))
    }
}

/// People known on this device: members of cached chats, matching `query` without diacritics.
pub fn local_people(store: &ChatStore, query: &str, limit: usize) -> Vec<User> {
    let q = fold(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let mut seen = std::collections::HashSet::new();
    let mut people: Vec<User> = store
        .conversations
        .values()
        .flat_map(|c| c.members.iter())
        .filter(|u| u.id != store.me.id)
        .filter(|u| fold(&u.display_name).contains(&q) || fold(&u.email).contains(&q))
        .filter(|u| seen.insert(u.id.clone()))
        .cloned()
        .collect();
    people.sort_by_key(|u| (u.display_name.to_lowercase(), u.id.clone()));
    people.truncate(limit);
    people
}

/// Where the shown results come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    /// Server answered.
    #[default]
    Online,
    /// Cached data of this device only (offline or the server was unreachable).
    Device,
}

/// Top-bar search state held by the app.
#[derive(Default)]
pub struct SearchState {
    pub open: bool,
    /// Query the current results belong to.
    pub searched: String,
    pub changed_at: Option<Instant>,
    pub loading: bool,
    pub source: Source,
    pub messages: Vec<Message>,
    pub people: Vec<User>,
    pub error: Option<&'static str>,
}

impl SearchState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn apply_online(&mut self, results: SearchResults) {
        self.loading = false;
        self.source = Source::Online;
        self.messages = results.messages.into_iter().map(|h| h.message).collect();
        self.people = results.people;
    }
}

/// Whether `query` is long enough to search.
pub fn is_searchable(query: &str) -> bool {
    query.trim().chars().count() >= MIN_QUERY_CHARS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_removes_diacritics_and_maps_d_stroke() {
        assert_eq!(fold("Biên bản họp"), "bien ban hop");
        assert_eq!(fold("Đức ĐỖ"), "duc do");
        assert_eq!(fold("họp dự án"), "hop du an");
    }

    #[test]
    fn fts_query_quotes_every_word_as_prefix() {
        assert_eq!(
            fts_query("Biên bản họp").as_deref(),
            Some("\"bien\"* \"ban\"* \"hop\"*")
        );
        assert_eq!(
            fts_query("a\"b OR c*").as_deref(),
            Some("\"a\"* \"b\"* \"or\"* \"c\"*")
        );
        assert_eq!(fts_query(" \"* "), None);
    }

    #[test]
    fn short_queries_are_not_searched() {
        assert!(!is_searchable(" a "));
        assert!(is_searchable("hồ"));
    }
}
