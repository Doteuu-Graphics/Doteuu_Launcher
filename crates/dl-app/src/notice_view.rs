//! Draws a notice document (from `dl_core::notices`) over the server banner.

use dl_core::{
    distribution::Location,
    notices::{Block, Doc, Span as DocSpan, youtube_thumbnail},
};
use freya::prelude::*;

use crate::{
    app::{AppState, open_link},
    home::GlassButton,
    palette::Palette,
    widgets::use_enter,
};

/// Images and video thumbnails a document needs, keyed by address.
pub fn image_sources(doc: &Doc) -> Vec<(String, Location)> {
    doc.blocks
        .iter()
        .filter_map(|b| match b {
            Block::Image { source, .. } => Some((source.to_string(), source.clone())),
            Block::Video { id, .. } => {
                let thumb = youtube_thumbnail(id);
                Some((thumb.to_string(), thumb))
            }
            _ => None,
        })
        .collect()
}

#[derive(PartialEq)]
pub struct NoticeOverlay {
    pub p: Palette,
    pub state: AppState,
}

impl Component for NoticeOverlay {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let (opacity, offset) = use_enter(state.settings.read().reduce_motion);
        let Some(open) = state.open_notice.read().clone() else {
            return rect().into_element();
        };
        let mut open_notice = state.open_notice;
        let images = state.notice_images.read().clone();
        let body = match &open.doc {
            None => label().text("공지를 불러오는 중…").color(p.muted).into_element(),
            Some(Err(e)) => label()
                .text(format!("공지를 불러오지 못했어요: {e}"))
                .color(p.danger)
                .into_element(),
            Some(Ok(doc)) => {
                // Many notices start with their own title; don't show it twice.
                let skip = matches!(doc.blocks.first(), Some(Block::Heading { spans, .. })
                    if spans.iter().map(|s| s.text.as_str()).collect::<String>().trim() == open.notice.title.trim());
                rect()
                    .width(Size::fill())
                    .spacing(12.)
                    .children(
                        doc.blocks
                            .iter()
                            .skip(usize::from(skip))
                            .map(|block| render_block(p, block, &images)),
                    )
                    .into_element()
            }
        };
        rect()
            .width(Size::fill())
            .height(Size::fill())
            .corner_radius(22.)
            .background(p.bg.with_a(225))
            .padding(Gaps::new(18., 22., 18., 26.))
            .spacing(10.)
            .opacity(opacity)
            .offset_y(offset)
            .content(Content::Flex)
            .child(
                rect()
                    .width(Size::fill())
                    .horizontal()
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .spacing(10.)
                    .child(
                        rect()
                            .width(Size::flex(1.))
                            .spacing(2.)
                            .child(
                                label()
                                    .text(open.notice.title.clone())
                                    .font_size(22.)
                                    .font_weight(FontWeight::BOLD)
                                    .color(p.text),
                            )
                            .children(
                                open.notice
                                    .published_at
                                    .as_deref()
                                    .map(|d| label().text(pretty_date(d)).font_size(12.).color(p.muted)),
                            ),
                    )
                    .child(GlassButton {
                        p,
                        text: "닫기",
                        on_press: EventHandler::new(move |_| open_notice.set(None)),
                    }),
            )
            .child(
                ScrollView::new().width(Size::fill()).height(Size::flex(1.)).child(
                    rect()
                        .width(Size::fill())
                        .padding(Gaps::new(4., 16., 12., 0.))
                        .child(body),
                ),
            )
            .into_element()
    }
}

fn styled_spans(p: Palette, spans: &[DocSpan], size: f32, base_color: Color, italic_all: bool) -> Paragraph {
    paragraph()
        .width(Size::fill())
        .font_size(size)
        .color(base_color)
        .spans_iter(spans.iter().map(move |s| {
            let mut span = Span::new(s.text.clone());
            if s.bold {
                span = span.font_weight(FontWeight::BOLD);
            }
            if s.italic || italic_all {
                span = span.font_slant(FontSlant::Italic);
            }
            if s.code {
                span = span.font_family("Consolas").color(p.key_text);
            }
            if s.link.is_some() {
                span = span.color(p.key_text).text_decoration(TextDecoration::Underline);
            }
            span
        }))
}

/// Text with links: one link opens on a click of the text; several get buttons below.
fn rich_text(p: Palette, spans: &[DocSpan], size: f32, color: Color, italic: bool) -> Element {
    let mut links: Vec<(String, String)> = vec![];
    for s in spans {
        if let Some(link) = &s.link
            && !links.iter().any(|(_, l)| l == link)
        {
            links.push((s.text.trim().to_owned(), link.clone()));
        }
    }
    let text = styled_spans(p, spans, size, color, italic);
    match links.len() {
        0 => text.into_element(),
        1 => {
            let link = links[0].1.clone();
            rect()
                .width(Size::fill())
                .child(text)
                .on_press(move |_| open_link(&link))
                .into_element()
        }
        _ => rect()
            .width(Size::fill())
            .spacing(6.)
            .child(text)
            .child(
                rect()
                    .horizontal()
                    .content(Content::wrap())
                    .spacing(6.)
                    .children(links.into_iter().map(|(label_text, link)| GlassButton {
                        p,
                        text: Box::leak(format!("↗ {label_text}").into_boxed_str()),
                        on_press: EventHandler::new(move |_| open_link(&link)),
                    })),
            )
            .into_element(),
    }
}

fn render_block(p: Palette, block: &Block, images: &std::collections::HashMap<String, bytes::Bytes>) -> Element {
    match block {
        Block::Heading { level, spans } => {
            let size = match level {
                1 => 24.,
                2 => 20.,
                _ => 17.,
            };
            let bold: Vec<DocSpan> = spans
                .iter()
                .cloned()
                .map(|mut s| {
                    s.bold = true;
                    s
                })
                .collect();
            rect()
                .margin(Gaps::new(6., 0., 0., 0.))
                .child(rich_text(p, &bold, size, p.text, false))
                .into_element()
        }
        Block::Paragraph(spans) => rich_text(p, spans, 15., p.text, false),
        Block::Quote(spans) => rect()
            .width(Size::fill())
            .corner_radius(10.)
            .background(p.key_soft.with_a(160))
            .padding(Gaps::new(10., 14., 10., 14.))
            .child(rich_text(p, spans, 14.5, p.muted, true))
            .into_element(),
        Block::List { ordered, items } => rect()
            .width(Size::fill())
            .spacing(6.)
            .children(items.iter().enumerate().map(|(i, item)| {
                rect()
                    .width(Size::fill())
                    .horizontal()
                    .content(Content::Flex)
                    .spacing(8.)
                    .child(
                        label()
                            .text(if *ordered { format!("{}.", i + 1) } else { "•".into() })
                            .color(p.muted)
                            .width(Size::px(22.)),
                    )
                    .child(
                        rect()
                            .width(Size::flex(1.))
                            .child(rich_text(p, item, 15., p.text, false)),
                    )
            }))
            .into_element(),
        Block::Code(text) => rect()
            .width(Size::fill())
            .corner_radius(10.)
            .background(p.surface_2)
            .padding(Gaps::new_all(12.))
            .child(
                label()
                    .text(text.clone())
                    .font_family("Consolas")
                    .font_size(13.)
                    .color(p.text),
            )
            .into_element(),
        Block::Rule => rect()
            .width(Size::fill())
            .height(Size::px(1.))
            .background(p.line)
            .into_element(),
        Block::Image { source, alt } => match images.get(&source.to_string()) {
            Some(bytes) => rect()
                .width(Size::fill())
                .max_height(Size::px(360.))
                .corner_radius(12.)
                .overflow(Overflow::Clip)
                .child(
                    ImageViewer::new((source.to_string(), bytes.clone()))
                        .decode_mode(DecodeMode::Custom(Size2D::new(1280., 720.)))
                        .width(Size::fill())
                        .height(Size::px(360.))
                        .aspect_ratio(AspectRatio::Min)
                        .image_cover(ImageCover::Center),
                )
                .into_element(),
            None => label()
                .text(format!(
                    "[이미지: {}]",
                    if alt.is_empty() { "불러오는 중" } else { alt }
                ))
                .color(p.muted)
                .into_element(),
        },
        Block::Video { id, url } => {
            let thumb = youtube_thumbnail(id).to_string();
            let url = url.clone();
            rect()
                .width(Size::px(480.))
                .height(Size::px(270.))
                .corner_radius(12.)
                .overflow(Overflow::Clip)
                .background(p.surface_2)
                .on_press(move |_| open_link(&url))
                .children(images.get(&thumb).cloned().map(|bytes| {
                    rect()
                        .position(Position::new_absolute().top(0.).left(0.))
                        .width(Size::fill())
                        .height(Size::fill())
                        .layer(1)
                        .child(
                            ImageViewer::new((thumb.clone(), bytes))
                                .width(Size::fill())
                                .height(Size::fill())
                                .aspect_ratio(AspectRatio::Max)
                                .image_cover(ImageCover::Center),
                        )
                }))
                .child(
                    rect()
                        .position(Position::new_absolute().top(0.).left(0.))
                        .width(Size::fill())
                        .height(Size::fill())
                        .layer(2)
                        .background(p.bg.with_a(70))
                        .main_align(Alignment::Center)
                        .cross_align(Alignment::Center)
                        .spacing(8.)
                        .child(
                            rect()
                                .width(Size::px(64.))
                                .height(Size::px(64.))
                                .corner_radius(32.)
                                .background(Color::from_rgb(230, 33, 23))
                                .main_align(Alignment::Center)
                                .cross_align(Alignment::Center)
                                .child(label().text("▶\u{FE0E}").font_size(26.).color(Color::WHITE)),
                        )
                        .child(label().text("YouTube에서 보기").font_size(13.).color(Color::WHITE)),
                )
                .into_element()
        }
    }
}

/// `2026-11-28T12:00:00+09:00` → `2026-11-28 12:00` (the date alone stays as is).
pub fn pretty_date(value: &str) -> String {
    match (value.get(0..10), value.get(11..16)) {
        (Some(date), Some(time)) if value.as_bytes().get(10) == Some(&b'T') => format!("{date} {time}"),
        (Some(date), _) => date.to_owned(),
        _ => value.to_owned(),
    }
}
