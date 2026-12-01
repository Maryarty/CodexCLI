//! Shared URL-link and URL-preserving wrapping helpers used across pickers,
//! approval prompts, and transcript history cells.

use std::borrow::Cow;
use std::ops::Range;

use linkify::{LinkFinder, LinkKind};
use rtwk::style::{Span, Style};
use rtwk::text::{LineBreaks, Text, TextWrap};

/// Byte ranges and destinations of `http://` / `https://` URLs in `text`.
pub(crate) fn web_url_ranges(text: &str) -> Vec<(Range<usize>, String)> {
    if !text.contains("http://") && !text.contains("https://") {
        return Vec::new();
    }
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    finder
        .spans(text)
        .filter_map(|span| {
            span.kind()?;
            let raw = span.as_str();
            let parsed = url::Url::parse(raw).ok()?;
            (matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some())
                .then(|| (span.start()..span.end(), raw.to_owned()))
        })
        .collect()
}

/// Inserts zero-width break opportunities (`U+200B`, dropped when painted by rtwk) where
/// slash-breakable URLs break beyond `LineBreaks::all()`: after `://` and after `?`.
fn breakable_url(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i..].starts_with("://") {
            out.push_str("://");
            i += 3;
            if i < bytes.len() && bytes[i] != b'/' {
                out.push('\u{200B}');
            }
            continue;
        }
        let Some(ch) = raw[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
        if ch == '?'
            && raw[i..]
                .chars()
                .next()
                .is_some_and(|next| !next.is_whitespace())
        {
            out.push('\u{200B}');
        }
    }
    out
}

/// Returns `text` with `breakable_url` applied to any web URLs inside it, for height measurement.
pub(crate) fn breakable_urls_text(text: &str) -> Cow<'_, str> {
    let urls = web_url_ranges(text);
    if urls.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + urls.len() * 4);
    let mut at = 0;
    for (range, _) in urls {
        out.push_str(&text[at..range.start]);
        out.push_str(&breakable_url(&text[range.clone()]));
        at = range.end;
    }
    out.push_str(&text[at..]);
    Cow::Owned(out)
}

/// Splits `text` into plain and OSC 8 linked `Span`s for pre-scanned `urls`; when `breakable` is
/// true, inserts zero-width break opportunities into URL display text while keeping link
/// destinations complete.
pub(crate) fn linked_spans_from(
    text: &str,
    urls: &[(Range<usize>, String)],
    style: &Style,
    breakable: bool,
) -> Vec<Span> {
    if text.is_empty() {
        return Vec::new();
    }
    if urls.is_empty() {
        return vec![Span::styled(text.to_owned(), style.clone())];
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (range, dest) in urls {
        if range.start > at {
            out.push(Span::styled(text[at..range.start].to_owned(), style.clone()));
        }
        let raw = &text[range.clone()];
        let span = if breakable {
            Span::styled(breakable_url(raw), style.clone().link(dest.as_str())).copy_as(raw)
        } else {
            Span::styled(raw.to_owned(), style.clone().link(dest.as_str()))
        };
        out.push(span);
        at = range.end;
    }
    if at < text.len() {
        out.push(Span::styled(text[at..].to_owned(), style.clone()));
    }
    out
}

/// Splits `text` into plain and OSC 8 linked `Span`s; when `breakable` is true, inserts
/// zero-width break opportunities into URL display text while keeping link destinations complete.
pub(crate) fn linked_spans(text: &str, style: &Style, breakable: bool) -> Vec<Span> {
    if text.is_empty() {
        return Vec::new();
    }
    let urls = web_url_ranges(text);
    linked_spans_from(text, &urls, style, breakable)
}

/// Builds a wrapped `Text` preserving complete OSC 8 URL destinations across wrapped lines.
pub(crate) fn linked_text(
    text: &str,
    style: Style,
    breaks: LineBreaks,
    breakable: bool,
) -> Text {
    let urls = web_url_ranges(text);
    if urls.is_empty() {
        Text::new(text.to_owned())
            .style(style)
            .wrap(TextWrap::Word)
            .line_breaks(breaks)
    } else {
        Text::rich(linked_spans_from(text, &urls, &style, breakable))
            .style(style)
            .wrap(TextWrap::Word)
            .line_breaks(breaks)
    }
}

/// URL-preserving `LineBreaks` matching the oracle's `adaptive_wrap_line`: `LineBreaks::empty()`
/// when `text` contains a URL-like token, `LineBreaks::all()` otherwise.
pub(crate) fn adaptive_breaks(text: &str) -> LineBreaks {
    if text_has_url_like(text) {
        LineBreaks::empty()
    } else {
        LineBreaks::all()
    }
}

/// Whether `text` contains a URL-like token (oracle `wrapping::is_url_like_token`):
/// `scheme://...` or bare `host[:port]/...`, `host[:port]?...`, `host[:port]#...`, or `www.<domain>`.
/// File paths like `tui/src/render/mod.rs` and `retry/backoff` are not matched.
pub(crate) fn text_has_url_like(text: &str) -> bool {
    text.split_ascii_whitespace().any(is_url_like_token)
}

fn is_url_like_token(raw: &str) -> bool {
    let token = raw.trim_matches(|c: char| {
        matches!(
            c,
            '(' | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | ','
                | '.'
                | ';'
                | ':'
                | '!'
                | '\''
                | '"'
        )
    });
    if token.is_empty() {
        return false;
    }
    is_absolute_url_like(token) || is_bare_url_like(token)
}

fn is_absolute_url_like(token: &str) -> bool {
    let Some((scheme, rest)) = token.split_once("://") else {
        return false;
    };
    if let Ok(parsed) = url::Url::parse(token) {
        let lower = parsed.scheme().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "http" | "https" | "ftp" | "ftps" | "ws" | "wss"
        ) {
            return parsed.host_str().is_some();
        }
        return true;
    }
    if scheme.is_empty() || rest.is_empty() {
        return false;
    }
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn is_bare_url_like(token: &str) -> bool {
    let (host_port, has_trailer) = match token.find(['/', '?', '#']) {
        Some(idx) => (&token[..idx], true),
        None => (token, false),
    };
    if host_port.is_empty()
        || (!has_trailer && !host_port.to_ascii_lowercase().starts_with("www."))
    {
        return false;
    }
    if host_port.starts_with('[') {
        return false;
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p))
            if !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) =>
        {
            (h, Some(p))
        }
        _ => (host_port, None),
    };
    if host.is_empty() {
        return false;
    }
    if let Some(p) = port
        && (p.len() > 5 || p.parse::<u16>().is_err())
    {
        return false;
    }
    host.eq_ignore_ascii_case("localhost") || is_ipv4(host) || is_domain_name(host)
}

fn is_ipv4(host: &str) -> bool {
    let mut count = 0;
    for part in host.split('.') {
        if part.is_empty() || part.parse::<u8>().is_err() {
            return false;
        }
        count += 1;
    }
    count == 4
}

fn is_domain_name(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if !host.contains('.') {
        return false;
    }
    let mut labels = host.split('.');
    let Some(tld) = labels.next_back() else {
        return false;
    };
    if !(2..=63).contains(&tld.len()) || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    labels.all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && label
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}
