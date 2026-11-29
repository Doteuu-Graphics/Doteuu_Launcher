//! Server notices: a small index (`notices.json`, Core MANIFEST_V1 §8) pointing at
//! Markdown or HTML documents the administrator writes (on GitHub or any web host).
//!
//! Both formats are turned into one safe document model ([`Doc`]) that the UI draws.
//! Nothing is executed: scripts, styles and unknown tags are dropped; links open in the
//! browser only when the player clicks them; YouTube links/iframes become a thumbnail
//! that opens the video in the browser.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    DataDirs,
    distribution::{LoadError, Location, fetch_limited, resolve_reference_url},
};

pub const MAX_INDEX_BYTES: u64 = 1024 * 1024;
pub const MAX_BODY_BYTES: u64 = 1024 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_ITEMS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Markdown,
    Html,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub title: String,
    /// Original `publishedAt` text, for display.
    pub published_at: Option<String>,
    /// Seconds since the epoch (UTC) parsed from `publishedAt`, for sorting.
    pub published_ts: Option<i64>,
    pub summary: Option<String>,
    /// Card thumbnail (C-8, MANIFEST_V1 §7.5). Decoration: not hash-pinned.
    pub image: Option<Location>,
    pub body: Location,
    pub kind: BodyKind,
    pub pinned: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIndex {
    format: Option<String>,
    schema_version: Option<u64>,
    #[serde(default)]
    items: Vec<RawItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawItem {
    id: Option<String>,
    title: Option<String>,
    published_at: Option<String>,
    summary: Option<String>,
    image: Option<String>,
    body: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    pinned: bool,
}

/// Parses `YYYY-MM-DD` or RFC 3339 (`YYYY-MM-DDTHH:MM[:SS][Z|±HH:MM]`) into UTC seconds.
pub fn parse_timestamp(value: &str) -> Option<i64> {
    let v = value.trim();
    let num = |s: &str| s.parse::<i64>().ok();
    let (y, mo, d) = (num(v.get(0..4)?)?, num(v.get(5..7)?)?, num(v.get(8..10)?)?);
    if v.get(4..5)? != "-" || v.get(7..8)? != "-" || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    // days from civil (Howard Hinnant)
    let (yy, mm) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut secs = days * 86400;
    if v.len() > 10 {
        let rest = &v[11..];
        let h = num(rest.get(0..2)?)?;
        let mi = num(rest.get(3..5)?)?;
        let mut tail = &rest[5..];
        let mut s = 0;
        if tail.starts_with(':') {
            s = num(tail.get(1..3)?)?;
            tail = &tail[3..];
        }
        if let Some(i) = tail.find(['Z', 'z', '+', '-']) {
            tail = &tail[i..];
        }
        secs += h * 3600 + mi * 60 + s;
        if let Some(sign @ ('+' | '-')) = tail.chars().next() {
            let oh = num(tail.get(1..3)?)?;
            let om = num(tail.get(4..6)?)?;
            let offset = oh * 3600 + om * 60;
            secs -= if sign == '+' { offset } else { -offset };
        }
    }
    Some(secs)
}

/// Parses a notices index. `base` is where it came from, for relative body addresses.
pub fn parse_index(bytes: &[u8], base: &Location) -> Result<Vec<Notice>, String> {
    let text = String::from_utf8_lossy(bytes);
    let raw: RawIndex =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("not valid JSON: {e}"))?;
    if raw.format.as_deref() != Some("dot.notices") {
        return Err(format!("not a dot. notices file (format {:?})", raw.format));
    }
    match raw.schema_version {
        Some(1) => {}
        Some(v) if v > 1 => return Err(format!("made for a newer launcher (schemaVersion {v})")),
        other => return Err(format!("unsupported schemaVersion {other:?}")),
    }
    let mut items: Vec<Notice> = raw
        .items
        .into_iter()
        .filter_map(|item| {
            // A broken entry is skipped, not fatal: notices are decoration.
            let id = item.id.filter(|v| !v.trim().is_empty())?;
            let title = item.title.filter(|v| !v.trim().is_empty())?;
            let body_url = item.body?;
            let body = resolve_reference_url(base, &body_url).ok()?;
            let kind = match item.kind.as_deref() {
                Some("markdown") => BodyKind::Markdown,
                Some("html") => BodyKind::Html,
                Some(_) => return None,
                None if body_url.to_ascii_lowercase().ends_with(".html")
                    || body_url.to_ascii_lowercase().ends_with(".htm") =>
                {
                    BodyKind::Html
                }
                None => BodyKind::Markdown,
            };
            Some(Notice {
                id,
                title,
                published_ts: item.published_at.as_deref().and_then(parse_timestamp),
                published_at: item.published_at,
                summary: item.summary.filter(|s| !s.trim().is_empty()),
                // a bad thumbnail address only loses the thumbnail
                image: item.image.and_then(|u| resolve_reference_url(base, &u).ok()),
                body,
                kind,
                pinned: item.pinned,
            })
        })
        .collect();
    // Pinned first, then newest first.
    items.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.published_ts.cmp(&a.published_ts)));
    items.truncate(MAX_ITEMS);
    Ok(items)
}

#[derive(Serialize, Deserialize)]
struct CachedIndex {
    source: String,
    document: String,
}

fn cache_file(dirs: &DataDirs, source: &Location) -> PathBuf {
    use sha2::{Digest, Sha256};
    let key = hex::encode(Sha256::digest(source.to_string().as_bytes()));
    dirs.root()
        .join("cache")
        .join("notices")
        .join(format!("{}.json", &key[..16]))
}

/// Loads the notices index, falling back to the last good copy when offline.
pub fn load_index(dirs: &DataDirs, source: &Location) -> Result<(Vec<Notice>, bool), LoadError> {
    let path = cache_file(dirs, source);
    match fetch_limited(source, MAX_INDEX_BYTES).and_then(|bytes| {
        parse_index(&bytes, source)
            .map(|items| (bytes, items))
            .map_err(LoadError::Download)
    }) {
        Ok((bytes, items)) => {
            if let Some(parent) = path.parent()
                && std::fs::create_dir_all(parent).is_ok()
                && let Ok(text) = serde_json::to_string(&CachedIndex {
                    source: source.to_string(),
                    document: String::from_utf8_lossy(&bytes).into_owned(),
                })
            {
                let _ = std::fs::write(&path, text);
            }
            Ok((items, false))
        }
        Err(error) => {
            let cached = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<CachedIndex>(&b).ok())
                .filter(|c| c.source == source.to_string())
                .and_then(|c| parse_index(c.document.as_bytes(), source).ok());
            cached.map(|items| (items, true)).ok_or(error)
        }
    }
}

// ------------------------------------------------------------------ document model

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// Absolute https link (or file path in development) to open on click.
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph(Vec<Span>),
    List {
        ordered: bool,
        items: Vec<Vec<Span>>,
    },
    Quote(Vec<Span>),
    Code(String),
    Rule,
    Image {
        source: Location,
        alt: String,
    },
    /// A YouTube video, shown as its thumbnail.
    Video {
        id: String,
        url: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

impl Doc {
    pub fn plain_text(&self) -> String {
        let spans = |s: &[Span]| s.iter().map(|x| x.text.as_str()).collect::<String>();
        self.blocks
            .iter()
            .map(|b| match b {
                Block::Heading { spans: s, .. } | Block::Paragraph(s) | Block::Quote(s) => spans(s),
                Block::List { items, .. } => items.iter().map(|i| spans(i)).collect::<Vec<_>>().join("\n"),
                Block::Code(t) => t.clone(),
                _ => String::new(),
            })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The YouTube video id of a watch, short, embed or youtu.be address.
pub fn youtube_id(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.");
    let id = match host {
        "youtu.be" => u.path_segments()?.next()?.to_owned(),
        "youtube.com" | "youtube-nocookie.com" => {
            let mut segs = u.path_segments()?;
            match segs.next()? {
                "watch" => u.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
                "embed" | "shorts" | "live" | "v" => segs.next()?.to_owned(),
                _ => return None,
            }
        }
        _ => return None,
    };
    (id.len() >= 6 && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then_some(id)
}

/// Only https links (or relative ones resolved against the document) are kept.
fn safe_link(base: &Location, href: &str) -> Option<String> {
    let href = href.trim();
    if href.starts_with("https://") {
        return url::Url::parse(href).ok().map(|u| u.to_string());
    }
    match resolve_reference_url(base, href).ok()? {
        Location::Remote(u) => Some(u.to_string()),
        Location::File(p) => Some(p.display().to_string()),
    }
}

fn safe_image(base: &Location, src: &str) -> Option<Location> {
    let src = src.trim();
    if src.starts_with("https://") {
        return url::Url::parse(src).ok().map(Location::Remote);
    }
    resolve_reference_url(base, src).ok()
}

struct Builder<'a> {
    base: &'a Location,
    blocks: Vec<Block>,
    spans: Vec<Span>,
    bold: u32,
    italic: u32,
    code: bool,
    link: Option<String>,
}

impl<'a> Builder<'a> {
    fn new(base: &'a Location) -> Self {
        Self {
            base,
            blocks: vec![],
            spans: vec![],
            bold: 0,
            italic: 0,
            code: false,
            link: None,
        }
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let span = Span {
            text: text.to_owned(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            code: self.code,
            link: self.link.clone(),
        };
        match self.spans.last_mut() {
            Some(last)
                if last.bold == span.bold
                    && last.italic == span.italic
                    && last.code == span.code
                    && last.link == span.link =>
            {
                last.text.push_str(&span.text)
            }
            _ => self.spans.push(span),
        }
    }

    fn take_spans(&mut self) -> Vec<Span> {
        let mut spans = std::mem::take(&mut self.spans);
        // Trim outer whitespace and collapse runs inside each span.
        for s in &mut spans {
            let collapsed = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let lead = s.text.starts_with(char::is_whitespace) && !collapsed.is_empty();
            let trail = s.text.ends_with(char::is_whitespace) && !collapsed.is_empty();
            s.text = format!(
                "{}{}{}",
                if lead { " " } else { "" },
                collapsed,
                if trail { " " } else { "" }
            );
        }
        if let Some(first) = spans.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = spans.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
        spans.retain(|s| !s.text.is_empty());
        spans
    }

    /// Ends the current paragraph. A paragraph that is only a YouTube link becomes a video.
    fn flush_paragraph(&mut self) {
        let spans = self.take_spans();
        if spans.is_empty() {
            return;
        }
        if spans.len() == 1
            && let Some(link) = &spans[0].link
            && let Some(id) = youtube_id(link)
        {
            self.blocks.push(Block::Video { id, url: link.clone() });
            return;
        }
        self.blocks.push(Block::Paragraph(spans));
    }

    fn image(&mut self, src: &str, alt: &str) {
        if let Some(id) = youtube_id(src) {
            self.flush_paragraph();
            self.blocks.push(Block::Video {
                id,
                url: src.to_owned(),
            });
        } else if let Some(source) = safe_image(self.base, src) {
            self.flush_paragraph();
            self.blocks.push(Block::Image {
                source,
                alt: alt.to_owned(),
            });
        }
    }

    fn video(&mut self, src: &str) {
        if let Some(id) = youtube_id(src) {
            self.flush_paragraph();
            let url = format!("https://www.youtube.com/watch?v={id}");
            self.blocks.push(Block::Video { id, url });
        }
    }
}

/// Markdown (CommonMark + tables/strikethrough off) to [`Doc`]. Raw HTML inside the
/// Markdown is read with the same safe HTML reader (images, YouTube iframes, links).
pub fn parse_markdown(text: &str, base: &Location) -> Doc {
    use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
    let mut b = Builder::new(base);
    let mut list: Option<(bool, Vec<Vec<Span>>)> = None;
    let mut in_item = false;
    let mut quote = false;
    let mut code_block: Option<String> = None;
    let mut image: Option<(String, String)> = None;
    let mut heading: Option<u8> = None;

    for event in Parser::new(text) {
        if let Some(code) = &mut code_block {
            match event {
                Event::Text(t) => code.push_str(&t),
                Event::End(TagEnd::CodeBlock) => b
                    .blocks
                    .push(Block::Code(code_block.take().unwrap_or_default().trim_end().to_owned())),
                _ => {}
            }
            continue;
        }
        if let Some((_, alt)) = &mut image {
            match event {
                Event::Text(t) => alt.push_str(&t),
                Event::End(TagEnd::Image) => {
                    let (src, alt) = image.take().unwrap_or_default();
                    b.image(&src, &alt);
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                b.flush_paragraph();
                heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    _ => 3,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                let spans = b.take_spans();
                if !spans.is_empty() {
                    b.blocks.push(Block::Heading {
                        level: heading.take().unwrap_or(3),
                        spans,
                    });
                }
            }
            Event::Start(Tag::Paragraph) => b.flush_paragraph(),
            Event::End(TagEnd::Paragraph) => {
                if !in_item && !quote {
                    b.flush_paragraph()
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                b.flush_paragraph();
                quote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                quote = false;
                let spans = b.take_spans();
                if !spans.is_empty() {
                    b.blocks.push(Block::Quote(spans));
                }
            }
            Event::Start(Tag::List(start)) => {
                b.flush_paragraph();
                list = Some((start.is_some(), vec![]));
            }
            Event::End(TagEnd::List(_)) => {
                if let Some((ordered, items)) = list.take()
                    && !items.is_empty()
                {
                    b.blocks.push(Block::List { ordered, items });
                }
            }
            Event::Start(Tag::Item) => in_item = true,
            Event::End(TagEnd::Item) => {
                in_item = false;
                let spans = b.take_spans();
                if let Some((_, items)) = &mut list {
                    items.push(spans);
                }
            }
            Event::Start(Tag::CodeBlock(_)) => {
                b.flush_paragraph();
                code_block = Some(String::new());
            }
            Event::Start(Tag::Strong) => b.bold += 1,
            Event::End(TagEnd::Strong) => b.bold = b.bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => b.italic += 1,
            Event::End(TagEnd::Emphasis) => b.italic = b.italic.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => b.link = safe_link(base, &dest_url),
            Event::End(TagEnd::Link) => b.link = None,
            Event::Start(Tag::Image { dest_url, .. }) => image = Some((dest_url.to_string(), String::new())),
            Event::Text(t) => b.text(&t),
            Event::Code(t) => {
                b.code = true;
                b.text(&t);
                b.code = false;
            }
            Event::SoftBreak => b.text(" "),
            Event::HardBreak => b.text("\n"),
            Event::Rule => {
                b.flush_paragraph();
                b.blocks.push(Block::Rule);
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                let fragment = parse_html(&html, base);
                if fragment
                    .blocks
                    .iter()
                    .any(|x| matches!(x, Block::Image { .. } | Block::Video { .. }))
                {
                    for block in fragment.blocks {
                        match block {
                            Block::Image { source, alt } => {
                                b.flush_paragraph();
                                b.blocks.push(Block::Image { source, alt });
                            }
                            Block::Video { id, url } => {
                                b.flush_paragraph();
                                b.blocks.push(Block::Video { id, url });
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    b.flush_paragraph();
    Doc { blocks: b.blocks }
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => {
                u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
            }
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut search = 0;
    while let Some(pos) = lower[search..].find(name) {
        let at = search + pos;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = lower[at + name.len()..].trim_start();
        if before_ok && after.starts_with('=') {
            let value_start = tag.len() - after.len() + 1;
            let value = tag[value_start..].trim_start();
            let (quote, body) = match value.chars().next()? {
                q @ ('"' | '\'') => (Some(q), &value[1..]),
                _ => (None, value),
            };
            let end = match quote {
                Some(q) => body.find(q)?,
                None => body
                    .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                    .unwrap_or(body.len()),
            };
            return Some(decode_entities(&body[..end]));
        }
        search = at + name.len();
    }
    None
}

/// A small, safe HTML reader for notices: headings, paragraphs, line breaks, bold/italic,
/// links, lists, quotes, code, rules, images and YouTube iframes. Everything else is
/// reduced to its text; `script`, `style` and `head` contents are dropped.
pub fn parse_html(html: &str, base: &Location) -> Doc {
    let mut b = Builder::new(base);
    let mut list: Option<(bool, Vec<Vec<Span>>)> = None;
    let mut in_item = false;
    let mut heading: Option<u8> = None;
    let mut quote = false;
    let mut pre: Option<String> = None;
    let mut rest = html;

    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            push_html_text(&mut b, &mut pre, rest);
            break;
        };
        push_html_text(&mut b, &mut pre, &rest[..lt]);
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |i| &rest[i + 3..]);
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match (name.as_str(), closing) {
            ("script" | "style" | "head" | "title", false) => {
                let close = format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                rest = lower.find(&close).map_or("", |i| {
                    let after = &rest[i..];
                    after.find('>').map_or("", |j| &after[j + 1..])
                });
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                b.flush_paragraph();
                heading = Some(name[1..].parse::<u8>().unwrap_or(3).min(3));
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => {
                let spans = b.take_spans();
                if !spans.is_empty() {
                    b.blocks.push(Block::Heading {
                        level: heading.take().unwrap_or(3),
                        spans,
                    });
                }
            }
            ("p" | "div" | "section" | "article" | "header" | "footer" | "main", _) => {
                if !in_item && !quote {
                    b.flush_paragraph()
                }
            }
            ("br", _) => b.text("\n"),
            ("strong" | "b", false) => b.bold += 1,
            ("strong" | "b", true) => b.bold = b.bold.saturating_sub(1),
            ("em" | "i", false) => b.italic += 1,
            ("em" | "i", true) => b.italic = b.italic.saturating_sub(1),
            ("code", false) => b.code = true,
            ("code", true) => b.code = false,
            ("a", false) => b.link = attr(tag, "href").and_then(|h| safe_link(base, &h)),
            ("a", true) => b.link = None,
            ("ul" | "ol", false) => {
                b.flush_paragraph();
                list = Some((name == "ol", vec![]));
            }
            ("ul" | "ol", true) => {
                // `<li>` may be left open (allowed in HTML).
                if in_item {
                    in_item = false;
                    let spans = b.take_spans();
                    if let Some((_, items)) = &mut list
                        && !spans.is_empty()
                    {
                        items.push(spans);
                    }
                }
                if let Some((ordered, items)) = list.take()
                    && !items.is_empty()
                {
                    b.blocks.push(Block::List { ordered, items });
                }
            }
            ("li", false) => {
                if in_item {
                    let spans = b.take_spans();
                    if let Some((_, items)) = &mut list {
                        items.push(spans);
                    }
                }
                in_item = true;
            }
            ("li", true) => {
                in_item = false;
                let spans = b.take_spans();
                if let Some((_, items)) = &mut list {
                    items.push(spans);
                }
            }
            ("blockquote", false) => {
                b.flush_paragraph();
                quote = true;
            }
            ("blockquote", true) => {
                quote = false;
                let spans = b.take_spans();
                if !spans.is_empty() {
                    b.blocks.push(Block::Quote(spans));
                }
            }
            ("pre", false) => {
                b.flush_paragraph();
                pre = Some(String::new());
            }
            ("pre", true) => {
                if let Some(code) = pre.take() {
                    b.blocks.push(Block::Code(code.trim_matches('\n').to_owned()));
                }
            }
            ("hr", _) => {
                b.flush_paragraph();
                b.blocks.push(Block::Rule);
            }
            ("img", false) => {
                if let Some(src) = attr(tag, "src") {
                    let alt = attr(tag, "alt").unwrap_or_default();
                    b.image(&src, &alt);
                }
            }
            ("iframe" | "embed", false) => {
                if let Some(src) = attr(tag, "src") {
                    b.video(&src);
                }
            }
            _ => {}
        }
    }
    if let Some((ordered, items)) = list.take()
        && !items.is_empty()
    {
        b.blocks.push(Block::List { ordered, items });
    }
    b.flush_paragraph();
    Doc { blocks: b.blocks }
}

fn push_html_text(b: &mut Builder<'_>, pre: &mut Option<String>, raw: &str) {
    let text = decode_entities(raw);
    match pre {
        Some(code) => code.push_str(&text),
        None => {
            if text.trim().is_empty() && b.spans.is_empty() {
                return;
            }
            b.text(&text);
        }
    }
}

/// Downloads and parses a notice body.
pub fn load_body(notice: &Notice) -> Result<Doc, LoadError> {
    let bytes = fetch_limited(&notice.body, MAX_BODY_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    Ok(match notice.kind {
        BodyKind::Markdown => parse_markdown(text, &notice.body),
        BodyKind::Html => parse_html(text, &notice.body),
    })
}

/// Downloads an image used inside a notice (size-limited, not hash-checked: notices change).
pub fn load_image(source: &Location) -> Result<Vec<u8>, LoadError> {
    fetch_limited(source, MAX_IMAGE_BYTES)
}

/// The thumbnail address YouTube publishes for a video id.
pub fn youtube_thumbnail(id: &str) -> Location {
    Location::Remote(url::Url::parse(&format!("https://img.youtube.com/vi/{id}/hqdefault.jpg")).expect("valid url"))
}

#[allow(dead_code)]
fn _assert_path(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Location {
        Location::Remote(url::Url::parse("https://example.com/notices/notices.json").unwrap())
    }

    #[test]
    fn index_sorts_pinned_then_newest_and_skips_broken_items() {
        let json = r#"{"format":"dot.notices","schemaVersion":1,"items":[
            {"id":"a","title":"오래된 공지","publishedAt":"2026-11-01T09:00:00+09:00","body":"a.md"},
            {"id":"b","title":"새 공지","publishedAt":"2026-11-28","body":"b.html"},
            {"id":"c","title":"고정","publishedAt":"2026-10-01","body":"c.md","pinned":true},
            {"id":"d","body":"no-title.md"},
            {"id":"e","title":"위험한 주소","body":"http://evil.example/x.md"}]}"#;
        let items = parse_index(json.as_bytes(), &base()).unwrap();
        let ids: Vec<_> = items.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
        assert_eq!(items[1].kind, BodyKind::Html);
        assert_eq!(
            items[0].body,
            Location::Remote(url::Url::parse("https://example.com/notices/c.md").unwrap())
        );
    }

    #[test]
    fn thumbnail_is_optional_and_a_bad_one_is_dropped() {
        let json = r#"{"format":"dot.notices","schemaVersion":1,"items":[
            {"id":"a","title":"썸네일","body":"a.md","image":"img/a.jpg"},
            {"id":"b","title":"나쁜 썸네일","body":"b.md","image":"http://evil.example/b.jpg"},
            {"id":"c","title":"없음","body":"c.md"}]}"#;
        let items = parse_index(json.as_bytes(), &base()).unwrap();
        assert_eq!(items.len(), 3);
        let image = |id: &str| items.iter().find(|n| n.id == id).unwrap().image.clone();
        assert_eq!(
            image("a"),
            Some(Location::Remote(url::Url::parse("https://example.com/notices/img/a.jpg").unwrap()))
        );
        assert_eq!(image("b"), None);
        assert_eq!(image("c"), None);
    }

    #[test]
    fn timestamps_respect_offsets() {
        assert_eq!(parse_timestamp("1970-01-01"), Some(0));
        assert_eq!(parse_timestamp("1970-01-01T09:00:00+09:00"), Some(0));
        assert_eq!(parse_timestamp("2000-03-01T00:00Z"), Some(951868800));
        assert_eq!(parse_timestamp("not a date"), None);
    }

    #[test]
    fn markdown_blocks_links_images_and_youtube() {
        let md = "# 업데이트 안내\n\n**새 모드**가 추가됐어요. [자세히](https://example.com/more) 보기.\n\n\
                  - 첫째\n- *둘째*\n\n> 점검은 오전 4시\n\n![지도](map.png)\n\nhttps://youtu.be/dQw4w9WgXcQ\n\n\
                  [영상](https://www.youtube.com/watch?v=dQw4w9WgXcQ)\n\n<iframe src=\"https://www.youtube.com/embed/dQw4w9WgXcQ\"></iframe>\n\n---\n\n<script>alert(1)</script>";
        let doc = parse_markdown(md, &base());
        assert!(matches!(&doc.blocks[0], Block::Heading { level: 1, spans } if spans[0].text == "업데이트 안내"));
        let Block::Paragraph(p) = &doc.blocks[1] else {
            panic!("{:?}", doc.blocks[1])
        };
        assert!(p[0].bold && p[0].text == "새 모드");
        assert!(p.iter().any(|s| s.link.as_deref() == Some("https://example.com/more")));
        assert!(
            matches!(&doc.blocks[2], Block::List { ordered: false, items } if items.len() == 2 && items[1][0].italic)
        );
        assert!(matches!(&doc.blocks[3], Block::Quote(_)));
        assert!(
            matches!(&doc.blocks[4], Block::Image { source: Location::Remote(u), .. } if u.as_str() == "https://example.com/notices/map.png")
        );
        // A bare autolinked YouTube URL is plain text in CommonMark; a link-only paragraph becomes a video.
        let videos = doc
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Video { id, .. } if id == "dQw4w9WgXcQ"))
            .count();
        assert!(videos >= 2, "{:?}", doc.blocks);
        assert!(doc.blocks.iter().any(|b| matches!(b, Block::Rule)));
        assert!(!doc.plain_text().contains("alert"));
    }

    #[test]
    fn html_is_read_safely() {
        let html = r#"<html><head><title>x</title><style>body{}</style></head><body>
            <h2>점검 안내</h2><p>내일 <b>오전 4시</b>부터 &amp; <a href="javascript:alert(1)">이것</a>
            <a href="https://example.com/a">링크</a></p>
            <ul><li>하나<li>둘</ul><img src="pic.jpg" alt="사진"><script>steal()</script>
            <iframe width="560" src='https://www.youtube.com/embed/abcdefghijk'></iframe><hr></body></html>"#;
        let doc = parse_html(html, &base());
        assert!(matches!(&doc.blocks[0], Block::Heading { level: 2, .. }));
        let Block::Paragraph(p) = &doc.blocks[1] else {
            panic!("{:?}", doc.blocks)
        };
        assert!(p.iter().any(|s| s.bold && s.text == "오전 4시"));
        assert!(p.iter().all(|s| s.link.as_deref() != Some("javascript:alert(1)")));
        assert!(p.iter().any(|s| s.link.as_deref() == Some("https://example.com/a")));
        assert!(p.iter().any(|s| s.text.contains('&')));
        assert!(matches!(&doc.blocks[2], Block::List { items, .. } if items.len() == 2));
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, Block::Image { alt, .. } if alt == "사진"))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, Block::Video { id, .. } if id == "abcdefghijk"))
        );
        assert!(!doc.plain_text().contains("steal"));
        assert!(!doc.plain_text().contains("body{}"));
    }

    #[test]
    fn youtube_ids() {
        assert_eq!(
            youtube_id("https://youtu.be/dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            youtube_id("https://m.youtube.com/shorts/dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(youtube_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
    }
}
