//! Safe CommonMark Markdown renderer (`pulldown-cmark` → egui layout) and `@mention` helpers.
//!
//! Contract (design.md §3.3):
//! - CommonMark via `pulldown-cmark`
//! - No raw HTML rendering: raw HTML is shown as plain text
//! - Links only for `https:`, `http:`, and `mailto:` (`http:` displays the URL);
//!   all other schemes (including `javascript:`, `data:`, `file:`) are shown as plain text
//!   and are never clickable
//! - Code blocks render in a monospace box
//! - `@[Tên](user_id)` highlights when `user_id` is in `mentions`, otherwise renders as plain text
use eframe::egui::{
    self, Color32, FontId, Frame, Margin, RichText, Stroke, Ui,
    epaint::text::{LayoutJob, TextFormat},
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::fonts::{font_bold, font_medium, font_regular};
use crate::theme::{Tokens, ds};

/// Inline style flags active on a text span.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

/// A parsed inline fragment inside a paragraph, list item, heading, or quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Span {
    Text {
        text: String,
        style: InlineStyle,
    },
    Link {
        label: String,
        url: String,
        style: InlineStyle,
    },
    Mention {
        label: String,
        user_id: String,
    },
    LineBreak,
}

/// A parsed top-level block of a chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<Vec<Span>>,
    },
    BlockQuote(Vec<Span>),
}

/// Structured output of parsing a Markdown message. Exposed for unit tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMarkdown {
    pub blocks: Vec<Block>,
}

/// Allowed URL scheme classification per design.md §3.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowedScheme {
    Https,
    Http,
    Mailto,
}

/// Classify `url` if it uses an allowed scheme (`https:`, `http:`, `mailto:`).
/// Rejects `javascript:`, `data:`, `file:`, relative paths, control chars, etc.
pub fn allowed_link_scheme(url: &str) -> Option<AllowedScheme> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") {
        Some(AllowedScheme::Https)
    } else if lower.starts_with("http://") {
        Some(AllowedScheme::Http)
    } else if lower.starts_with("mailto:") && trimmed.len() > "mailto:".len() {
        Some(AllowedScheme::Mailto)
    } else {
        None
    }
}

/// Format the display label for an allowed link.
/// For `http:`, design.md §3.3 requires showing the URL visibly.
fn link_display_label(label: &str, url: &str, scheme: AllowedScheme) -> String {
    let trimmed_url = url.trim();
    let trimmed_label = label.trim();
    match scheme {
        AllowedScheme::Http => {
            if trimmed_label.is_empty()
                || trimmed_label.eq_ignore_ascii_case(trimmed_url)
                || trimmed_label.trim_end_matches('/') == trimmed_url.trim_end_matches('/')
            {
                trimmed_url.to_owned()
            } else {
                format!("{trimmed_label} ({trimmed_url})")
            }
        }
        AllowedScheme::Https | AllowedScheme::Mailto => {
            if trimmed_label.is_empty() {
                trimmed_url.to_owned()
            } else {
                label.to_owned()
            }
        }
    }
}

/// Parse CommonMark `source` into safe blocks, highlighting `@[Tên](user_id)` only
/// when `user_id` is listed in `allowed_mentions`.
pub fn parse_markdown(source: &str, allowed_mentions: &[String]) -> ParsedMarkdown {
    let parser = Parser::new_ext(source, Options::empty());
    let mut blocks: Vec<Block> = Vec::new();
    let mut current_spans: Vec<Span> = Vec::new();
    let mut style = InlineStyle::default();

    // Active container state.
    let mut in_code_block = false;
    let mut code_lang: Option<String> = None;
    let mut code_buf = String::new();

    let mut heading_level: Option<u8> = None;
    let mut in_blockquote = false;

    // List stack (we flatten nested lists into items with indentation if needed).
    let mut list_stack: Vec<(bool, u64, Vec<Vec<Span>>)> = Vec::new();
    let mut in_list_item = false;

    // Active link/mention state.
    struct ActiveLink {
        dest_url: String,
        is_mention: bool,
        text: String,
        style: InlineStyle,
    }
    let mut active_link: Option<ActiveLink> = None;

    let flush_spans = |spans: &mut Vec<Span>,
                       blocks: &mut Vec<Block>,
                       heading_level: &mut Option<u8>,
                       in_blockquote: bool,
                       in_list_item: bool,
                       list_stack: &mut Vec<(bool, u64, Vec<Vec<Span>>)>| {
        if spans.is_empty() {
            return;
        }
        let taken = std::mem::take(spans);
        if let Some(level) = heading_level.take() {
            blocks.push(Block::Heading {
                level,
                spans: taken,
            });
        } else if in_list_item && let Some((_, _, items)) = list_stack.last_mut() {
            items.push(taken);
        } else if in_blockquote {
            blocks.push(Block::BlockQuote(taken));
        } else {
            blocks.push(Block::Paragraph(taken));
        }
    };

    for event in parser {
        if in_code_block {
            match event {
                Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t) => {
                    code_buf.push_str(&t);
                }
                Event::End(TagEnd::CodeBlock) => {
                    in_code_block = false;
                    let code = code_buf.trim_end_matches('\n').to_owned();
                    code_buf.clear();
                    blocks.push(Block::CodeBlock {
                        language: code_lang.take(),
                        code,
                    });
                }
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(Tag::Paragraph) if !in_list_item && !in_blockquote => {
                current_spans.clear();
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                if !in_list_item && !in_blockquote {
                    flush_spans(
                        &mut current_spans,
                        &mut blocks,
                        &mut heading_level,
                        in_blockquote,
                        in_list_item,
                        &mut list_stack,
                    );
                } else if !current_spans.is_empty() {
                    current_spans.push(Span::LineBreak);
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    in_list_item,
                    &mut list_stack,
                );
                heading_level = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    in_list_item,
                    &mut list_stack,
                );
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    in_list_item,
                    &mut list_stack,
                );
                in_blockquote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                while matches!(current_spans.last(), Some(Span::LineBreak)) {
                    current_spans.pop();
                }
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    true,
                    in_list_item,
                    &mut list_stack,
                );
                in_blockquote = false;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    in_list_item,
                    &mut list_stack,
                );
                in_code_block = true;
                code_buf.clear();
                code_lang = match kind {
                    CodeBlockKind::Fenced(lang) => {
                        let l = lang.trim();
                        if l.is_empty() {
                            None
                        } else {
                            Some(l.to_owned())
                        }
                    }
                    CodeBlockKind::Indented => None,
                };
            }
            Event::Start(Tag::List(start)) => {
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    in_list_item,
                    &mut list_stack,
                );
                let (ordered, start_num) = match start {
                    Some(n) => (true, n),
                    None => (false, 1),
                };
                list_stack.push((ordered, start_num, Vec::new()));
            }
            Event::End(TagEnd::List(_)) => {
                if let Some((ordered, start, items)) = list_stack.pop()
                    && !items.is_empty()
                {
                    if let Some((_, _, parent_items)) = list_stack.last_mut() {
                        parent_items.extend(items);
                    } else {
                        blocks.push(Block::List {
                            ordered,
                            start,
                            items,
                        });
                    }
                }
            }
            Event::Start(Tag::Item) => {
                in_list_item = true;
                current_spans.clear();
            }
            Event::End(TagEnd::Item) => {
                while matches!(current_spans.last(), Some(Span::LineBreak)) {
                    current_spans.pop();
                }
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    true,
                    &mut list_stack,
                );
                in_list_item = false;
            }
            Event::Start(Tag::Strong) => style.bold = true,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                let dest = dest_url.to_string();
                let is_mention = allowed_mentions.iter().any(|id| id == &dest)
                    && strip_trailing_mention_at(&mut current_spans);
                active_link = Some(ActiveLink {
                    dest_url: dest,
                    is_mention,
                    text: String::new(),
                    style,
                });
            }
            Event::End(TagEnd::Link) => {
                if let Some(link) = active_link.take() {
                    if link.is_mention {
                        current_spans.push(Span::Mention {
                            label: format!("@{}", link.text),
                            user_id: link.dest_url,
                        });
                    } else if let Some(scheme) = allowed_link_scheme(&link.dest_url) {
                        let label = link_display_label(&link.text, &link.dest_url, scheme);
                        current_spans.push(Span::Link {
                            label,
                            url: link.dest_url.trim().to_owned(),
                            style: link.style,
                        });
                    } else {
                        // Disallowed scheme (e.g. `javascript:`, `data:`) or non-member mention:
                        // render as plain, non-clickable text.
                        let plain = if link.text.is_empty() {
                            link.dest_url
                        } else {
                            link.text
                        };
                        push_text(&mut current_spans, &plain, link.style);
                    }
                }
            }
            Event::Text(text) => {
                if let Some(link) = &mut active_link {
                    link.text.push_str(&text);
                } else {
                    push_text(&mut current_spans, &text, style);
                }
            }
            Event::Code(code) => {
                if let Some(link) = &mut active_link {
                    link.text.push_str(&code);
                } else {
                    push_text(
                        &mut current_spans,
                        &code,
                        InlineStyle {
                            code: true,
                            ..style
                        },
                    );
                }
            }
            // Raw HTML is NEVER interpreted or dropped — always shown verbatim as text.
            Event::Html(html) | Event::InlineHtml(html) => {
                let text = html.trim_end_matches('\n');
                if !text.is_empty() {
                    if let Some(link) = &mut active_link {
                        link.text.push_str(text);
                    } else {
                        push_text(&mut current_spans, text, style);
                    }
                }
            }
            Event::SoftBreak => {
                if let Some(link) = &mut active_link {
                    link.text.push(' ');
                } else {
                    push_text(&mut current_spans, " ", style);
                }
            }
            Event::HardBreak => {
                if let Some(link) = &mut active_link {
                    link.text.push('\n');
                } else {
                    current_spans.push(Span::LineBreak);
                }
            }
            Event::Rule => {
                flush_spans(
                    &mut current_spans,
                    &mut blocks,
                    &mut heading_level,
                    in_blockquote,
                    in_list_item,
                    &mut list_stack,
                );
                blocks.push(Block::Paragraph(vec![Span::Text {
                    text: "───".into(),
                    style: InlineStyle::default(),
                }]));
            }
            _ => {}
        }
    }

    if in_code_block && !code_buf.is_empty() {
        blocks.push(Block::CodeBlock {
            language: code_lang.take(),
            code: code_buf.trim_end_matches('\n').to_owned(),
        });
    }
    flush_spans(
        &mut current_spans,
        &mut blocks,
        &mut heading_level,
        in_blockquote,
        in_list_item,
        &mut list_stack,
    );

    ParsedMarkdown { blocks }
}

/// If the trailing text span ends with `@` (at start of span or after whitespace/punctuation),
/// remove that `@` and return `true`.
fn strip_trailing_mention_at(spans: &mut Vec<Span>) -> bool {
    let Some(Span::Text { text, style }) = spans.last_mut() else {
        return false;
    };
    if style.code || !text.ends_with('@') {
        return false;
    }
    let before_at = &text[..text.len() - 1];
    if let Some(prev) = before_at.chars().next_back()
        && prev.is_alphanumeric()
    {
        return false;
    }
    text.pop();
    if text.is_empty() {
        spans.pop();
    }
    true
}

fn push_text(spans: &mut Vec<Span>, text: &str, style: InlineStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(Span::Text {
        text: prev,
        style: prev_style,
    }) = spans.last_mut()
        && *prev_style == style
    {
        prev.push_str(text);
        return;
    }
    spans.push(Span::Text {
        text: text.to_owned(),
        style,
    });
}

/// Render parsed CommonMark into `ui` using VietSoft `Tokens` and `ds::*`.
pub fn render_markdown(
    ui: &mut Ui,
    source: &str,
    allowed_mentions: &[String],
    text_color: Color32,
) {
    let parsed = parse_markdown(source, allowed_mentions);
    let t = Tokens::of(ui);

    for (idx, block) in parsed.blocks.iter().enumerate() {
        if idx > 0 {
            ui.add_space(4.0);
        }
        match block {
            Block::Paragraph(spans) => {
                render_spans(ui, spans, text_color, ds::TEXT_SMALL, false);
            }
            Block::Heading { level, spans } => {
                let size = match level {
                    1 => ds::TEXT_H3,
                    2 => ds::TEXT_LABEL,
                    _ => ds::TEXT_SMALL,
                };
                render_spans(ui, spans, text_color, size, true);
            }
            Block::CodeBlock { code, .. } => {
                Frame::new()
                    .fill(t.muted_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_SM)
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(code)
                                    .font(FontId::monospace(ds::TEXT_BADGE))
                                    .color(t.heading),
                            )
                            .wrap(),
                        );
                    });
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                for (i, item) in items.iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        let marker = if *ordered {
                            format!("{}.", start + i as u64)
                        } else {
                            "•".to_owned()
                        };
                        ui.label(
                            RichText::new(marker)
                                .font(font_medium(ds::TEXT_SMALL))
                                .color(text_color),
                        );
                        ui.vertical(|ui| {
                            render_spans(ui, item, text_color, ds::TEXT_SMALL, false);
                        });
                    });
                }
            }
            Block::BlockQuote(spans) => {
                Frame::new()
                    .fill(t.muted_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_SM)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        render_spans(ui, spans, t.muted_fg, ds::TEXT_SMALL, false);
                    });
            }
        }
    }
}

fn render_spans(
    ui: &mut Ui,
    spans: &[Span],
    text_color: Color32,
    font_size: f32,
    force_bold: bool,
) {
    let t = Tokens::of(ui);
    let has_links = spans.iter().any(|s| matches!(s, Span::Link { .. }));

    if !has_links {
        // Fast path: single wrapped LayoutJob preserves smooth wrapping and line breaks.
        let mut job = LayoutJob::default();
        for span in spans {
            append_span_to_job(&mut job, span, &t, text_color, font_size, force_bold);
        }
        ui.add(egui::Label::new(job).wrap());
        return;
    }

    // Mixed text + clickable links: split by line breaks and render inline with `horizontal_wrapped`.
    let mut lines: Vec<&[Span]> = Vec::new();
    let mut start = 0;
    for (i, span) in spans.iter().enumerate() {
        if matches!(span, Span::LineBreak) {
            lines.push(&spans[start..i]);
            start = i + 1;
        }
    }
    if start <= spans.len() {
        lines.push(&spans[start..]);
    }

    for line in lines {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for span in line {
                match span {
                    Span::Link { label, url, style } => {
                        let font = font_for_style(*style, font_size, force_bold);
                        let mut text = RichText::new(label)
                            .font(font)
                            .color(t.primary_strong)
                            .underline();
                        if style.italic {
                            text = text.italics();
                        }
                        if ui.link(text).on_hover_text(url).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                    }
                    other => {
                        let mut job = LayoutJob::default();
                        append_span_to_job(&mut job, other, &t, text_color, font_size, force_bold);
                        ui.add(egui::Label::new(job).wrap());
                    }
                }
            }
        });
    }
}

fn font_for_style(style: InlineStyle, font_size: f32, force_bold: bool) -> FontId {
    if style.code {
        FontId::monospace(font_size - 1.0)
    } else if style.bold || force_bold {
        font_bold(font_size)
    } else {
        font_regular(font_size)
    }
}

fn append_span_to_job(
    job: &mut LayoutJob,
    span: &Span,
    t: &Tokens,
    text_color: Color32,
    font_size: f32,
    force_bold: bool,
) {
    match span {
        Span::Text { text, style } => {
            let mut fmt = TextFormat {
                font_id: font_for_style(*style, font_size, force_bold),
                color: text_color,
                italics: style.italic,
                ..Default::default()
            };
            if style.code {
                fmt.background = t.muted_bg;
                fmt.color = t.heading;
            }
            job.append(text, 0.0, fmt);
        }
        Span::Mention { label, .. } => {
            let fmt = TextFormat {
                font_id: font_bold(font_size),
                color: t.primary_strong,
                background: t.info_bg,
                ..Default::default()
            };
            job.append(label, 0.0, fmt);
        }
        Span::Link { label, style, .. } => {
            let fmt = TextFormat {
                font_id: font_for_style(*style, font_size, force_bold),
                color: t.primary_strong,
                italics: style.italic,
                underline: Stroke::new(1.0, t.primary_strong),
                ..Default::default()
            };
            job.append(label, 0.0, fmt);
        }
        Span::LineBreak => {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font_regular(font_size),
                    color: text_color,
                    ..Default::default()
                },
            );
        }
    }
}

/// Extract unique `user_id` values from `@[Tên](user_id)` tokens in `body`,
/// ignoring fenced/inline code.
pub fn extract_mentions(body: &str) -> Vec<String> {
    let parser = Parser::new_ext(body, Options::empty());
    let mut ids = Vec::new();
    let mut in_code_block = false;
    let mut prev_ends_with_at = false;

    for event in parser {
        if in_code_block {
            if matches!(event, Event::End(TagEnd::CodeBlock)) {
                in_code_block = false;
            }
            continue;
        }
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                in_code_block = true;
                prev_ends_with_at = false;
            }
            Event::Text(text) => {
                prev_ends_with_at = text.ends_with('@')
                    && text[..text.len() - 1]
                        .chars()
                        .next_back()
                        .is_none_or(|c| !c.is_alphanumeric());
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                if prev_ends_with_at {
                    let id = dest_url.trim();
                    if !id.is_empty()
                        && allowed_link_scheme(id).is_none()
                        && !ids.iter().any(|existing| existing == id)
                    {
                        ids.push(id.to_owned());
                    }
                }
                prev_ends_with_at = false;
            }
            Event::Code(_) | Event::SoftBreak | Event::HardBreak | Event::End(_) => {
                prev_ends_with_at = false;
            }
            _ => {}
        }
    }
    ids
}

/// `@[Tên](user_id)` as `@Tên`, for one-line previews that show text without Markdown.
/// Excerpts are cut to a fixed length, so a token cut inside its id is shortened too.
pub fn plain_mentions(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("@[") {
        out.push_str(&rest[..start]);
        let token = &rest[start + 2..];
        let Some((name, after)) = token
            .split_once("](")
            .filter(|(name, _)| !name.contains(['[', '\n']))
        else {
            out.push_str("@[");
            rest = token;
            continue;
        };
        out.push('@');
        out.push_str(name);
        let id_end = after.find(|c: char| c == ')' || c.is_whitespace());
        rest = match id_end {
            Some(end) if after[end..].starts_with(')') => &after[end + 1..],
            Some(end) => &after[end..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// A message as one line of plain text, for previews: Markdown markers are dropped and
/// mentions read `@Tên`.
pub fn plain_text(source: &str) -> String {
    let source = plain_mentions(source);
    let mut out = String::with_capacity(source.len());
    for event in Parser::new_ext(&source, Options::empty()) {
        match event {
            Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t) => {
                out.push_str(&t)
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            )
            | Event::Start(Tag::List(_)) => out.push(' '),
            _ => {}
        }
    }
    let words: Vec<&str> = out.split_whitespace().map(without_cut_marker).collect();
    words.join(" ")
}

/// Excerpts are cut to a fixed length, which can leave bold or code opened and never closed.
/// Only a marker that starts a word is dropped, so `2**10` stays.
fn without_cut_marker(word: &str) -> &str {
    ["**", "`"]
        .iter()
        .find_map(|marker| word.strip_prefix(marker).filter(|rest| !rest.is_empty()))
        .unwrap_or(word)
}

/// Find an active `@query` at the end of `draft` for the `@` suggestion popup.
/// Returns `(start_byte_of_at, query_without_at)`.
pub fn active_mention_query(draft: &str) -> Option<(usize, &str)> {
    let at_pos = draft.rfind('@')?;
    // `@` must be at start or preceded by whitespace.
    if at_pos > 0
        && !draft[..at_pos]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
    {
        return None;
    }
    let query = &draft[at_pos + 1..];
    // Stop suggesting once the user inserts a newline or brackets (already a mention token).
    if query.contains('\n') || query.contains('[') || query.contains(']') || query.contains('(') {
        return None;
    }
    Some((at_pos, query))
}

/// Replace `&draft[at_pos..]` with `@[display_name](user_id) `.
pub fn insert_mention(draft: &mut String, at_pos: usize, display_name: &str, user_id: &str) {
    if at_pos <= draft.len() && draft.is_char_boundary(at_pos) {
        draft.truncate(at_pos);
        let safe_name = display_name.replace(['[', ']'], "");
        draft.push_str(&format!("@[{safe_name}]({user_id}) "));
    }
}

/// Fold Vietnamese diacritics and `đ/Đ` → `d`, lowercased, for accent-insensitive matching.
pub fn fold_vi(input: &str) -> String {
    input
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(|c| match c {
            'đ' | 'Đ' => 'd'.to_lowercase(),
            other => other.to_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_bold_italic_inline_code_and_code_block() {
        let src = "**Hạn chót** *thứ Sáu* dùng `cargo test`\n\n```rust\nfn main() {}\n```";
        let parsed = parse_markdown(src, &[]);
        assert_eq!(parsed.blocks.len(), 2);
        match &parsed.blocks[0] {
            Block::Paragraph(spans) => {
                assert!(spans.iter().any(|s| matches!(
                    s,
                    Span::Text { text, style } if text == "Hạn chót" && style.bold && !style.italic
                )));
                assert!(spans.iter().any(|s| matches!(
                    s,
                    Span::Text { text, style } if text == "thứ Sáu" && style.italic && !style.bold
                )));
                assert!(spans.iter().any(|s| matches!(
                    s,
                    Span::Text { text, style } if text == "cargo test" && style.code
                )));
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
        assert_eq!(
            parsed.blocks[1],
            Block::CodeBlock {
                language: Some("rust".into()),
                code: "fn main() {}".into(),
            }
        );
    }

    #[test]
    fn renders_bulleted_and_numbered_lists() {
        let src = "- Một\n- Hai\n\n1. Đầu tiên\n2. Thứ hai";
        let parsed = parse_markdown(src, &[]);
        assert_eq!(parsed.blocks.len(), 2);
        assert!(matches!(
            &parsed.blocks[0],
            Block::List {
                ordered: false,
                items,
                ..
            } if items.len() == 2
        ));
        assert!(matches!(
            &parsed.blocks[1],
            Block::List {
                ordered: true,
                start: 1,
                items,
            } if items.len() == 2
        ));
    }

    #[test]
    fn hostile_raw_html_is_shown_as_plain_text() {
        for hostile in [
            "<b>x</b>",
            "<script>alert(1)</script>",
            "<img src=x onerror=alert(1)>",
            "Trước <a href=\"https://evil.test\">click</a> sau",
        ] {
            let parsed = parse_markdown(hostile, &[]);
            assert!(!parsed.blocks.is_empty(), "must not drop {hostile}");
            let mut combined = String::new();
            for block in &parsed.blocks {
                match block {
                    Block::Paragraph(spans) => {
                        for span in spans {
                            match span {
                                Span::Text { text, .. } => combined.push_str(text),
                                Span::Link { .. } => {
                                    panic!("raw HTML produced clickable link for {hostile}")
                                }
                                _ => {}
                            }
                        }
                    }
                    other => panic!("unexpected block for raw HTML {hostile}: {other:?}"),
                }
            }
            assert!(
                combined.contains('<') && combined.contains('>'),
                "raw HTML tags must be preserved as literal text for {hostile}, got {combined:?}"
            );
        }
    }

    #[test]
    fn hostile_link_schemes_are_not_clickable() {
        for hostile in [
            "[bấm](javascript:alert(1))",
            "[bấm](JAVASCRIPT:void(0))",
            "[bấm](  javascript:alert(1))",
            "[bấm](data:text/html,<script>alert(1)</script>)",
            "[bấm](file:///etc/passwd)",
            "[bấm](vbscript:msgbox(1))",
            "[bấm](javascript:\nalert(1))",
        ] {
            let parsed = parse_markdown(hostile, &[]);
            for block in &parsed.blocks {
                if let Block::Paragraph(spans) = block {
                    for span in spans {
                        assert!(
                            !matches!(span, Span::Link { .. }),
                            "hostile link must not be clickable: {hostile} -> {span:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn allowed_links_work_and_http_shows_url() {
        let src = "[VietSoft](https://vietsoft.vn) và [Nội bộ](http://intranet.local/doc) và [Thư](mailto:hi@vietsoft.vn)";
        let parsed = parse_markdown(src, &[]);
        let Block::Paragraph(spans) = &parsed.blocks[0] else {
            panic!("expected paragraph");
        };
        let links: Vec<(&str, &str)> = spans
            .iter()
            .filter_map(|s| match s {
                Span::Link { label, url, .. } => Some((label.as_str(), url.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            links,
            vec![
                ("VietSoft", "https://vietsoft.vn"),
                (
                    "Nội bộ (http://intranet.local/doc)",
                    "http://intranet.local/doc"
                ),
                ("Thư", "mailto:hi@vietsoft.vn"),
            ]
        );
    }

    #[test]
    fn mentions_highlight_only_for_allowed_members() {
        let src = "Chào @[Linh Trần](u-linh) và @[Người Ngoài](u-other)";
        let parsed = parse_markdown(src, &["u-linh".into()]);
        let Block::Paragraph(spans) = &parsed.blocks[0] else {
            panic!("expected paragraph");
        };
        assert!(spans.iter().any(|s| matches!(
            s,
            Span::Mention { label, user_id } if label == "@Linh Trần" && user_id == "u-linh"
        )));
        assert!(!spans.iter().any(|s| matches!(
            s,
            Span::Mention { user_id, .. } if user_id == "u-other"
        )));
        assert!(
            !spans.iter().any(|s| matches!(s, Span::Link { .. })),
            "non-member mention must not become a link"
        );
        let plain: String = spans
            .iter()
            .filter_map(|s| match s {
                Span::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(plain.contains("@Người Ngoài"), "got plain text: {plain:?}");
    }

    #[test]
    fn previews_show_mentions_as_names() {
        assert_eq!(
            plain_mentions("Nhờ @[Linh Trần](u-linh) và @[Đức](u-duc) xem"),
            "Nhờ @Linh Trần và @Đức xem"
        );
        assert_eq!(plain_mentions("@[Linh](00000000-00"), "@Linh");
        assert_eq!(plain_mentions("a@[b] và [c](d)"), "a@[b] và [c](d)");
    }

    #[test]
    fn previews_drop_markdown_markers() {
        assert_eq!(
            plain_text("Lịch **demo thứ Sáu** đã _chốt_, xem `v2`"),
            "Lịch demo thứ Sáu đã chốt, xem v2"
        );
        assert_eq!(
            plain_text("# Việc\n\n- một\n- [hai](https://example.test)\n> ba"),
            "Việc một hai ba"
        );
        assert_eq!(plain_text("@[Linh](u1) xem **nhé**"), "@Linh xem nhé");
        // Cut by the excerpt length.
        assert_eq!(plain_text("Lịch **demo thứ Sá"), "Lịch demo thứ Sá");
        assert_eq!(plain_text("2**10 và a * b"), "2**10 và a * b");
    }

    #[test]
    fn mention_query_and_extraction() {
        assert_eq!(active_mention_query("Chào @Lin"), Some((6, "Lin")));
        assert_eq!(active_mention_query("@"), Some((0, "")));
        assert_eq!(active_mention_query("email@domain"), None);
        assert_eq!(active_mention_query("@[Linh](u1)"), None);

        let mut draft = "Nhờ @lin".to_owned();
        let (pos, _) = active_mention_query(&draft).unwrap();
        insert_mention(&mut draft, pos, "Linh Trần", "u-linh");
        assert_eq!(draft, "Nhờ @[Linh Trần](u-linh) ");
        assert_eq!(extract_mentions(&draft), vec!["u-linh".to_owned()]);
        assert_eq!(fold_vi("Đức Trần"), "duc tran");
    }
}
