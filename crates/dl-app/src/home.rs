//! Home: the chosen server over its banner (name, status, MOTD, play), the notices down the
//! right side (a pressed card opens in place), and the server picker popup.

use bytes::Bytes;
use dl_core::{
    distribution::{Edition, Server},
    notices::Notice,
};
use freya::{animation::*, prelude::*};

use crate::{
    play::PlayState,
    app::{AppState, Live, Notices, ServerList, TOP_BAR},
    palette::Palette,
    widgets::{PrimaryButton, card, chip, use_enter},
};

/// Banner image (or gradient) filling its parent. `decode` caps the decoded size so a
/// large banner does not stay in memory at full size.
pub fn backdrop(p: Palette, id: &str, banner: Option<Bytes>, decode: (f32, f32)) -> Element {
    let layer = rect()
        .position(Position::new_absolute().top(0.).left(0.))
        .width(Size::fill())
        .height(Size::fill())
        .layer(1);
    match banner {
        Some(bytes) => layer
            .overflow(Overflow::Clip)
            .child(
                ImageViewer::new((format!("{id}@{}x{}", decode.0, decode.1), bytes))
                    .decode_mode(DecodeMode::Custom(Size2D::new(decode.0, decode.1)))
                    .width(Size::fill())
                    .height(Size::fill())
                    .aspect_ratio(AspectRatio::Max)
                    .image_cover(ImageCover::Center),
            )
            .into_element(),
        None => layer
            .background(
                LinearGradient::new()
                    .angle(135.)
                    .stop((p.key_soft, 0.))
                    .stop((p.bg, 75.)),
            )
            .into_element(),
    }
}

/// Darkens the banner so text stays readable. On the home page the banner stays bright in
/// the middle; on other pages only a strip at the top shows through. The element tree is the
/// same on every page (two stacked layers) so switching pages only changes the fills.
pub fn scrim(p: Palette, home: bool) -> Element {
    let full = || {
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(2)
    };
    let (vertical, horizontal) = if home {
        (
            LinearGradient::new()
                .angle(0.)
                .stop((p.bg.with_a(190), 0.))
                .stop((p.bg.with_a(90), 22.))
                .stop((p.bg.with_a(150), 45.))
                .stop((p.bg.with_a(225), 68.))
                .stop((p.bg.with_a(255), 100.)),
            LinearGradient::new()
                .angle(270.)
                .stop((p.bg.with_a(200), 0.))
                .stop((p.bg.with_a(90), 40.))
                .stop((p.bg.with_a(0), 70.)),
        )
    } else {
        (
            LinearGradient::new()
                .angle(0.)
                .stop((p.bg.with_a(130), 0.))
                .stop((p.bg.with_a(215), 12.))
                .stop((p.bg.with_a(248), 24.))
                .stop((p.bg.with_a(255), 36.))
                .stop((p.bg.with_a(255), 100.)),
            LinearGradient::new()
                .angle(270.)
                .stop((p.bg.with_a(60), 0.))
                .stop((p.bg.with_a(0), 50.)),
        )
    };
    rect()
        .position(Position::new_absolute().top(0.).left(0.))
        .width(Size::fill())
        .height(Size::fill())
        .layer(2)
        .child(full().background(vertical))
        .child(full().background(horizontal))
        .into_element()
}

#[derive(PartialEq)]
pub struct Home {
    pub p: Palette,
    pub reduce_motion: bool,
    pub state: AppState,
}

impl Component for Home {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let (opacity, offset) = use_enter(self.reduce_motion);
        let list = state.servers.read().clone();
        let reload = EventHandler::new(move |_| state.reload());

        let ServerList::Ready(loaded) = list.clone() else {
            let (title, body, show_retry) = match list {
                ServerList::Loading => ("서버 목록을 불러오는 중이에요…".to_owned(), None, false),
                ServerList::NotConfigured => {
                    // the official launcher with no server yet: one line in place (D-L13)
                    return rect()
                        .width(Size::fill())
                        .height(Size::fill())
                        .main_align(Alignment::Center)
                        .cross_align(Alignment::Center)
                        .padding(Gaps::new(TOP_BAR, 40., 40., 40.))
                        .child(rect().width(Size::px(600.)).opacity(opacity).child(crate::widgets::DistributionField { p, state }))
                        .into_element();
                }
                ServerList::BadSource(m) | ServerList::Failed(m) => ("서버 목록을 불러오지 못했어요.".to_owned(), Some(m), true),
                ServerList::Ready(_) => unreachable!(),
            };
            return message_card(p, opacity, title, body, show_retry.then_some(reload)).into_element();
        };
        let Some(server) = state.chosen() else {
            return message_card(
                p,
                opacity,
                "이 런처에서 보여 줄 수 있는 서버가 없어요.".into(),
                None,
                Some(reload),
            )
            .into_element();
        };
        let live = state.live.read().get(&server.id).cloned();
        let notices = state.notices.read().clone();
        let offline = loaded.stale_because.is_some();

        // the server on the left, low on the banner; notices down the right side
        rect()
            .width(Size::fill())
            .height(Size::fill())
            .padding(Gaps::new(TOP_BAR, 32., 26., 44.))
            .horizontal()
            .content(Content::Flex)
            .spacing(28.)
            .opacity(opacity)
            .offset_y(offset)
            .child(
                rect()
                    .width(Size::flex(1.))
                    .height(Size::fill())
                    .main_align(Alignment::End)
                    .child(Hero {
                        p,
                        state,
                        server: server.clone(),
                        live,
                    }),
            )
            .child(NoticePanel { p, state, notices, offline, reload })
            .into_element()
    }
}

fn message_card(
    p: Palette,
    opacity: f32,
    title: String,
    body: Option<String>,
    retry: Option<EventHandler<()>>,
) -> impl IntoElement {
    rect()
        .width(Size::fill())
        .height(Size::fill())
        .main_align(Alignment::Center)
        .cross_align(Alignment::Center)
        .padding(Gaps::new(TOP_BAR, 40., 40., 40.))
        .child(
            card(p)
                .width(Size::px(560.))
                .opacity(opacity)
                .child(
                    label()
                        .text(title)
                        .font_size(17.)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .color(p.text),
                )
                .children(body.map(|b| label().text(b).font_size(12.5).color(p.muted)))
                .children(retry.map(|on_press| {
                    rect().child(PrimaryButton {
                        p,
                        text: "다시 불러오기",
                        enabled: true,
                        on_press,
                    })
                })),
        )
}

#[derive(PartialEq)]
struct Hero {
    p: Palette,
    state: AppState,
    server: Server,
    live: Option<Live>,
}

impl Component for Hero {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let server = &self.server;
        let bedrock_elsewhere = server.edition == Edition::Bedrock && !cfg!(target_os = "windows");

        let (dot, status_text, motd) = match &self.live {
            None | Some(Live::Checking) => (p.muted, "상태 확인 중…".to_owned(), vec![]),
            Some(Live::Online(s)) => {
                let players = match (s.online_players, s.max_players) {
                    (Some(n), Some(m)) => format!("{n} / {m}명 접속 중"),
                    (Some(n), None) => format!("{n}명 접속 중"),
                    _ => "접속 인원 알 수 없음".into(),
                };
                (
                    p.online,
                    format!("온라인 · {players} · {}ms", s.latency_ms),
                    s.motd.clone(),
                )
            }
            Some(Live::Offline(_)) => (p.danger, "오프라인 (응답 없음)".to_owned(), vec![]),
        };
        let refresh = {
            let server = server.clone();
            move |_| state.refresh_live(&server)
        };

        rect()
            .width(Size::fill())
            .spacing(10.)
            // icon, name and who can join
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(14.)
                    .child(server_icon(p, &server.id, &server.name, state.icons.read().get(&server.id).cloned(), 56.))
                    .child(label().text(server.name.clone()).font_size(52.).font_weight(FontWeight::BOLD).color(p.text))
                    .child(chip(p, server.players().label(), true)),
            )
            // live status + MOTD
            .child(
                // pressing the status line pings the server again
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(8.)
                    .on_press(refresh)
                    .child(rect().width(Size::px(9.)).height(Size::px(9.)).corner_radius(5.).background(dot))
                    .child(label().text(status_text).font_size(13.5).color(p.text)),
            )
            .children(motd.into_iter().take(2).map(|line| label().text(line).font_size(15.).color(p.text).max_lines(1)))
            .children(
                server
                    .description
                    .clone()
                    .map(|d| label().text(d).font_size(14.).color(p.muted).max_width(Size::px(640.))),
            )
            .child(if bedrock_elsewhere {
                // D-L3: Bedrock only runs on Windows; elsewhere explain how to join.
                rect()
                    .spacing(6.)
                    .margin(Gaps::new(6., 0., 0., 0.))
                    .padding(Gaps::new_symmetric(12., 16.))
                    .corner_radius(14.)
                    .background(p.glass_strong)
                    .child(label().text("이 PC에서는 Bedrock을 실행할 수 없어요.").font_weight(FontWeight::SEMI_BOLD).color(p.text))
                    .child(
                        label()
                            .text(format!(
                                "휴대폰·콘솔·Windows PC의 Minecraft에서 서버 탭 → 서버 추가에 주소 {} 포트 {}를 넣어 접속하세요.",
                                server.host, server.port
                            ))
                            .font_size(12.5)
                            .color(p.muted),
                    )
                    .child(
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .child(GlassButton {
                                p,
                                text: "주소 복사",
                                on_press: EventHandler::new({
                                    let address = format!("{}:{}", server.host, server.port);
                                    move |_| {
                                        let _ = Clipboard::set(address.clone());
                                    }
                                }),
                            })
                            .child(PickServerButton { p, state }),
                    )
                    .into_element()
            } else if server.edition == Edition::Java {
                play_area(p, self.state, server.clone())
            } else {
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(14.)
                    .margin(Gaps::new(6., 0., 0., 0.))
                    .child(PrimaryButton { p, text: "플레이", enabled: false, on_press: EventHandler::new(|_| {}) })
                    .child(PickServerButton { p, state })
                    .child(label().text("Bedrock 실행은 곧 지원돼요").font_size(12.5).color(p.muted))
                    .into_element()
            })
    }
}

/// Play button, progress and result for a Java server (L2)
fn play_area(p: Palette, state: AppState, server: Server) -> Element {
    let current = state.play.read().clone();
    let busy = current.busy();
    let cancel = state.play_cancel.read().clone();
    let status = match &current {
        PlayState::Idle => label().text("").font_size(12.5).color(p.muted),
        PlayState::Checking => label().text("게임 파일을 확인하는 중…").font_size(12.5).color(p.text),
        PlayState::Downloading { done, total } => label()
            .text(format!(
                "게임 파일 받는 중… {} / {} MB ({}%)",
                done >> 20,
                total >> 20,
                if *total > 0 { done * 100 / total } else { 0 }
            ))
            .font_size(12.5)
            .color(p.text),
        PlayState::Syncing { done, total } => label()
            .text(format!("서버의 모드·설정 맞추는 중… {done} / {total}"))
            .font_size(12.5)
            .color(p.text),
        PlayState::SigningIn => label().text("로그인을 확인하는 중…").font_size(12.5).color(p.text),
        PlayState::Started => label().text("게임을 실행했어요. 곧 서버로 접속해요.").font_size(12.5).color(p.key_text),
        PlayState::Waiting(t) => label().text(t.clone()).font_size(12.5).color(p.key_text),
        PlayState::Failed(t) => label().text(t.clone()).font_size(12.5).color(p.danger),
        PlayState::ConfirmHosts(hosts) => label()
            .text(format!("이 서버는 처음 보는 곳에서도 파일을 받아요: {}. 허용할까요?", hosts.join(", ")))
            .font_size(12.5)
            .color(p.text),
    };
    let allow_hosts = match &current {
        PlayState::ConfirmHosts(hosts) => Some(hosts.clone()),
        _ => None,
    };
    let on_play = {
        let server = server.clone();
        let cancel = cancel.clone();
        move |_| crate::play::start(state, server.clone(), cancel.clone())
    };
    let groups = state.options.read().get(&server.id).cloned().unwrap_or_default();
    let group_row = (!groups.is_empty()).then(|| {
        let server_id = server.id.clone();
        rect()
            .horizontal()
            .cross_align(Alignment::Center)
            .spacing(8.)
            .child(label().text("선택 설치").font_size(12.5).color(p.muted))
            .children(groups.into_iter().map(move |(g, on)| {
                let server_id = server_id.clone();
                let mut options = state.options;
                let name = g.name.clone();
                let button = GlassButton {
                    p,
                    text: if on { "켜짐" } else { "꺼짐" },
                    on_press: EventHandler::new(move |_| {
                        let game_dir = dl_core::game::GameDirs::new(&crate::boot().dirs).instance(&server_id);
                        if dl_core::sync::set_group(&game_dir, &g.id, !on).is_ok()
                            && let Some(list) = options.write().get_mut(&server_id)
                            && let Some(entry) = list.iter_mut().find(|(x, _)| x.id == g.id)
                        {
                            entry.1 = !on;
                        }
                    }),
                };
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(6.)
                    .child(label().text(name).font_size(12.5).color(p.text))
                    .child(button)
                    .into_element()
            }))
            .into_element()
    });
    rect()
        .spacing(8.)
        .margin(Gaps::new(6., 0., 0., 0.))
        .child(play_row(p, state, server, busy, cancel, status, allow_hosts, on_play))
        .children(group_row)
        .into_element()
}

#[allow(clippy::too_many_arguments)]
fn play_row(
    p: Palette,
    state: AppState,
    server: Server,
    busy: bool,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    status: Label,
    allow_hosts: Option<Vec<String>>,
    on_play: impl FnMut(()) + 'static,
) -> Element {
    rect()
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(14.)
        .child(PrimaryButton { p, text: if busy { "준비 중…" } else { "플레이" }, enabled: !busy, on_press: EventHandler::new(on_play) })
        .child(PickServerButton { p, state })
        .child(status)
        .children(allow_hosts.map(|hosts| {
            let server = server.clone();
            let cancel = cancel.clone();
            GlassButton {
                p,
                text: "허용하고 계속",
                on_press: EventHandler::new(move |_| {
                    let game_dir = dl_core::game::GameDirs::new(&crate::boot().dirs).instance(&server.id);
                    let mut play = state.play;
                    match dl_core::sync::trust_hosts(&game_dir, &hosts) {
                        Ok(()) => crate::play::start(state, server.clone(), cancel.clone()),
                        Err(e) => play.set(PlayState::Failed(format!("허용을 저장하지 못했어요 ({e})."))),
                    }
                }),
            }
            .into_element()
        }))
        .children(busy.then(|| {
            let cancel = cancel.clone();
            GlassButton {
                p,
                text: "취소",
                on_press: EventHandler::new(move |_| cancel.store(true, std::sync::atomic::Ordering::Relaxed)),
            }
            .into_element()
        }))
        .into_element()
}

/// Notice list width, and its width while a notice is open
const PANEL_WIDTH: f32 = 340.;
const PANEL_OPEN_WIDTH: f32 = 480.;
/// Card thumbnail height and the whole card's height (thumbnail + title + date)
const THUMB_HEIGHT: f32 = 150.;
const CARD_HEIGHT: f32 = THUMB_HEIGHT + 62.;
const CARD_GAP: f32 = 12.;

/// Notices down the right side, newest first (pinned ones stay on top, MANIFEST_V1 §7.5).
/// Cards show a thumbnail and the title; cards leaving the top or bottom of the list fade out.
/// A pressed card widens the panel and opens in place, its body scrolling inside the card.
#[derive(PartialEq)]
struct NoticePanel {
    p: Palette,
    state: AppState,
    notices: Notices,
    offline: bool,
    reload: EventHandler<()>,
}

impl Component for NoticePanel {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let reduce = state.settings.read().reduce_motion;
        let open = state.open_notice.read().clone();
        let target = if open.is_some() { PANEL_OPEN_WIDTH } else { PANEL_WIDTH };
        let width = use_animation_transition(target, move |from: f32, to: f32| {
            AnimNum::new(from, to).time(if reduce { 1 } else { 260 }).ease(Ease::Out)
        });
        let width = width.get().value();
        let scroll = use_scroll_controller(ScrollConfig::default);

        let (items, status): (Vec<Notice>, Option<String>) = match self.notices.clone() {
            Notices::None => (vec![], Some("공지가 없어요".into())),
            Notices::Loading => (vec![], Some("불러오는 중…".into())),
            Notices::Failed(e) => (vec![], Some(format!("불러오지 못했어요: {e}"))),
            Notices::Ready { items, stale } => {
                let status = if items.is_empty() {
                    Some("공지가 없어요".into())
                } else if stale {
                    Some("저장해 둔 공지예요".into())
                } else {
                    None
                };
                (items, status)
            }
        };
        let status = status.or(self.offline.then(|| "인터넷 연결이 안 돼 저장해 둔 목록이에요".to_owned()));

        let body: Element = if let Some(open) = open {
            OpenCard { p, state, open }.into_element()
        } else if items.is_empty() {
            rect().into_element()
        } else {
            // fade each card by how far it has left the visible area
            let y = scroll.position().y;
            let view = (*scroll.bounds.read()).map(|(_, viewport)| viewport.height).unwrap_or(f32::MAX);
            let fade = CARD_HEIGHT * 0.6;
            let images = state.notice_images.read().clone();
            ScrollView::new_controlled(scroll)
                .width(Size::fill())
                .height(Size::flex(1.))
                .show_scrollbar(false)
                .spacing(CARD_GAP)
                .children(items.into_iter().enumerate().map(|(i, notice)| {
                    let top = i as f32 * (CARD_HEIGHT + CARD_GAP) + y;
                    let above = ((top + fade) / fade).clamp(0., 1.);
                    let below = ((view - top - CARD_HEIGHT + fade) / fade).clamp(0., 1.);
                    let thumb = notice.image.as_ref().and_then(|l| images.get(&l.to_string()).cloned());
                    NoticeCard {
                        p,
                        state,
                        notice,
                        thumb,
                        opacity: above.min(below),
                    }
                    .into_element()
                }))
                .into_element()
        };

        rect()
            .width(Size::px(width))
            .height(Size::fill())
            .spacing(10.)
            .content(Content::Flex)
            .child(
                rect()
                    .width(Size::fill())
                    .horizontal()
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .spacing(8.)
                    .child(label().text("공지").font_size(15.).font_weight(FontWeight::SEMI_BOLD).color(p.text))
                    .child(
                        label()
                            .text(status.unwrap_or_default())
                            .font_size(12.)
                            .color(p.muted)
                            .width(Size::flex(1.))
                            .max_lines(1),
                    )
                    .child(GlassButton { p, text: "다시 불러오기", on_press: self.reload.clone() }),
            )
            .child(body)
    }
}

/// A notice in the list: thumbnail (or a plain tile) and the title.
#[derive(PartialEq)]
struct NoticeCard {
    p: Palette,
    state: AppState,
    notice: Notice,
    thumb: Option<Bytes>,
    opacity: f32,
}

impl Component for NoticeCard {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let mut hover = use_state(|| false);
        let notice = self.notice.clone();
        let date = self.notice.published_at.as_deref().map(crate::notice_view::pretty_date);
        rect()
            .width(Size::fill())
            .height(Size::px(CARD_HEIGHT))
            .corner_radius(16.)
            .overflow(Overflow::Clip)
            .opacity(self.opacity)
            .background(if *hover.read() { p.glass_strong } else { p.glass })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| state.open(notice.clone()))
            .child(thumbnail(p, &self.notice, self.thumb.clone(), THUMB_HEIGHT))
            .child(
                rect()
                    .width(Size::fill())
                    .padding(Gaps::new(10., 14., 10., 14.))
                    .spacing(3.)
                    .child(
                        label()
                            .text(self.notice.title.clone())
                            .font_weight(FontWeight::SEMI_BOLD)
                            .color(p.text)
                            .max_lines(1),
                    )
                    .child(label().text(date.unwrap_or_default()).font_size(12.).color(p.muted).max_lines(1)),
            )
    }
}

/// The card's picture: the notice thumbnail, or a tile in the accent colour with the pin mark.
fn thumbnail(p: Palette, notice: &Notice, bytes: Option<Bytes>, height: f32) -> Element {
    let key = notice.image.as_ref().map(|l| l.to_string()).unwrap_or_default();
    rect()
        .width(Size::fill())
        .height(Size::px(height))
        .background(
            LinearGradient::new()
                .angle(135.)
                .stop((p.key_soft, 0.))
                .stop((p.surface_2, 100.)),
        )
        .children(bytes.map(|bytes| {
            ImageViewer::new((format!("{key}@thumb"), bytes))
                .decode_mode(DecodeMode::Custom(Size2D::new(960., 540.)))
                .width(Size::fill())
                .height(Size::fill())
                .aspect_ratio(AspectRatio::Max)
                .image_cover(ImageCover::Center)
                .into_element()
        }))
        .children(notice.pinned.then(|| {
            rect()
                .position(Position::new_absolute().top(10.).left(10.))
                .layer(1)
                .child(chip(p, "고정", true))
                .into_element()
        }))
        .into_element()
}

/// An opened notice: the card grows into the panel and its contents scroll inside it.
#[derive(PartialEq)]
struct OpenCard {
    p: Palette,
    state: AppState,
    open: crate::app::OpenNotice,
}

impl Component for OpenCard {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let (opacity, offset) = use_enter(state.settings.read().reduce_motion);
        let mut open_notice = state.open_notice;
        let images = state.notice_images.read().clone();
        let notice = &self.open.notice;
        let thumb = notice.image.as_ref().and_then(|l| images.get(&l.to_string()).cloned());
        rect()
            .width(Size::fill())
            .height(Size::flex(1.))
            .corner_radius(18.)
            .overflow(Overflow::Clip)
            .background(p.bg.with_a(235))
            .opacity(opacity)
            .offset_y(offset)
            .child(
                ScrollView::new().width(Size::fill()).height(Size::fill()).child(
                    rect()
                        .width(Size::fill())
                        .child(thumbnail(p, notice, thumb, 200.))
                        .child(
                            rect()
                                .width(Size::fill())
                                .padding(Gaps::new(16., 22., 24., 22.))
                                .spacing(12.)
                                .child(
                                    rect()
                                        .width(Size::fill())
                                        .spacing(3.)
                                        .child(
                                            label()
                                                .text(notice.title.clone())
                                                .font_size(21.)
                                                .font_weight(FontWeight::BOLD)
                                                .color(p.text),
                                        )
                                        .children(notice.published_at.as_deref().map(|d| {
                                            label()
                                                .text(crate::notice_view::pretty_date(d))
                                                .font_size(12.)
                                                .color(p.muted)
                                        })),
                                )
                                .child(crate::notice_view::doc_body(p, &self.open, &images)),
                        ),
                ),
            )
            // close stays in the corner while the body scrolls
            .child(
                rect()
                    .position(Position::new_absolute().top(12.).right(12.))
                    .layer(5)
                    .child(GlassButton { p, text: "닫기", on_press: EventHandler::new(move |_| open_notice.set(None)) }),
            )
    }
}

/// Opens the server picker; sits next to the play button.
#[derive(PartialEq)]
struct PickServerButton {
    p: Palette,
    state: AppState,
}

impl Component for PickServerButton {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let mut hover = use_state(|| false);
        let mut picker = self.state.picker_open;
        rect()
            .padding(Gaps::new_symmetric(10., 18.))
            .corner_radius(12.)
            .background(if *hover.read() { p.glass_strong } else { p.glass })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| picker.set(true))
            .child(label().text("서버 선택").font_weight(FontWeight::SEMI_BOLD).color(p.text))
    }
}

/// Small translucent button for use over images.
#[derive(PartialEq)]
pub struct GlassButton {
    pub p: Palette,
    pub text: &'static str,
    pub on_press: EventHandler<()>,
}

impl Component for GlassButton {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let p = self.p;
        let on_press = self.on_press.clone();
        rect()
            .padding(Gaps::new_symmetric(6., 12.))
            .corner_radius(8.)
            .background(if *hover.read() { p.glass_strong } else { p.glass })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| on_press.call(()))
            .child(label().text(self.text).font_size(12.5).color(p.text))
    }
}

/// Popup listing every server of the distribution, with live status.
#[derive(PartialEq)]
pub struct ServerPicker {
    pub p: Palette,
    pub state: AppState,
}

impl Component for ServerPicker {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let (opacity, offset) = use_enter(state.settings.read().reduce_motion);
        let servers = match &*state.servers.read() {
            ServerList::Ready(loaded) => loaded.distribution.servers.clone(),
            _ => vec![],
        };
        // Refresh every server's status once when the popup opens.
        use_hook({
            let servers = servers.clone();
            move || servers.iter().for_each(|s| state.refresh_live(s))
        });
        let chosen = state.chosen().map(|s| s.id);
        let mut picker = state.picker_open;
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(20)
            .background(p.bg.with_a(170))
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .on_press(move |_| picker.set(false))
            .child(
                rect()
                    .width(Size::px(600.))
                    .max_height(Size::percent(80.))
                    .corner_radius(22.)
                    .background(p.surface)
                    .padding(Gaps::new_all(20.))
                    .spacing(12.)
                    .opacity(opacity)
                    .offset_y(offset)
                    .on_press(|e: Event<PressEventData>| e.stop_propagation())
                    .child(
                        rect()
                            .width(Size::fill())
                            .horizontal()
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .child(
                                label()
                                    .text("서버 선택")
                                    .font_size(20.)
                                    .font_weight(FontWeight::BOLD)
                                    .color(p.text)
                                    .width(Size::flex(1.)),
                            )
                            .child(GlassButton {
                                p,
                                text: "닫기",
                                on_press: EventHandler::new(move |_| picker.set(false)),
                            }),
                    )
                    .child(
                        ScrollView::new().width(Size::fill()).max_height(Size::px(460.)).child(
                            rect()
                                .width(Size::fill())
                                .spacing(8.)
                                .children(servers.into_iter().map(|server| PickerRow {
                                    p,
                                    state,
                                    selected: chosen.as_deref() == Some(server.id.as_str()),
                                    live: state.live.read().get(&server.id).cloned(),
                                    server,
                                })),
                        ),
                    ),
            )
    }
}

#[derive(PartialEq)]
struct PickerRow {
    p: Palette,
    state: AppState,
    server: Server,
    selected: bool,
    live: Option<Live>,
}

impl Component for PickerRow {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let mut hover = use_state(|| false);
        let server = self.server.clone();
        let mut picker = state.picker_open;
        let (dot, status) = match &self.live {
            None | Some(Live::Checking) => (p.muted, "확인 중".to_owned()),
            Some(Live::Online(s)) => (
                p.online,
                match (s.online_players, s.max_players) {
                    (Some(n), Some(m)) => format!("{n}/{m}명"),
                    _ => "온라인".into(),
                },
            ),
            Some(Live::Offline(_)) => (p.danger, "오프라인".to_owned()),
        };
        let s = &self.server;
        rect()
            .width(Size::fill())
            .horizontal()
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .spacing(14.)
            .padding(Gaps::new_symmetric(12., 14.))
            .corner_radius(14.)
            .background(if self.selected {
                p.key_soft
            } else if *hover.read() {
                p.surface_2
            } else {
                Color::TRANSPARENT
            })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| {
                state.select(&server);
                picker.set(false);
            })
            .child(server_icon(p, &s.id, &s.name, state.icons.read().get(&s.id).cloned(), 40.))
            .child(
                rect()
                    .width(Size::flex(1.))
                    .spacing(4.)
                    .child(
                        rect()
                            .horizontal()
                            .cross_align(Alignment::Center)
                            .spacing(8.)
                            .child(
                                label()
                                    .text(s.name.clone())
                                    .font_size(16.)
                                    .font_weight(FontWeight::SEMI_BOLD)
                                    .color(p.text),
                            )
                            .child(chip(p, s.edition.label(), s.edition == Edition::Java)),
                    )
                    .children(
                        s.description
                            .clone()
                            .map(|d| label().text(d).font_size(12.).color(p.muted).max_lines(1)),
                    ),
            )
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(6.)
                    .child(
                        rect()
                            .width(Size::px(8.))
                            .height(Size::px(8.))
                            .corner_radius(4.)
                            .background(dot),
                    )
                    .child(label().text(status).font_size(12.5).color(p.text)),
            )
    }
}

/// The current background slide fading in over the previous one (MANIFEST_V1 §7.8)
#[derive(PartialEq)]
pub struct Slide {
    pub p: Palette,
    /// Changes with the server and the slide, so a new slide starts its own fade
    pub key: String,
    pub bytes: Option<Bytes>,
    pub reduce_motion: bool,
}

impl Component for Slide {
    fn render(&self) -> impl IntoElement {
        let reduce = self.reduce_motion;
        let anim = use_animation(move |conf| {
            conf.on_creation(OnCreation::Run);
            AnimNum::new(0., 1.).time(if reduce { 1 } else { 700 }).ease(Ease::InOut)
        });
        let opacity = anim.get().value();
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(1)
            .opacity(opacity)
            .child(backdrop(self.p, &self.key, self.bytes.clone(), (1920., 1080.)))
    }
}

/// A server icon (or its first letter on a key-coloured tile)
pub fn server_icon(p: Palette, id: &str, name: &str, icon: Option<Bytes>, size: f32) -> Element {
    let tile = rect()
        .width(Size::px(size))
        .height(Size::px(size))
        .corner_radius(size * 0.24)
        .overflow(Overflow::Clip);
    match icon {
        Some(bytes) => tile
            .child(
                ImageViewer::new((format!("icon:{id}@{size}"), bytes))
                    .decode_mode(DecodeMode::Custom(Size2D::new(size * 2., size * 2.)))
                    .width(Size::fill())
                    .height(Size::fill())
                    .aspect_ratio(AspectRatio::Max)
                    .image_cover(ImageCover::Center),
            )
            .into_element(),
        None => tile
            .background(p.key_soft)
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .child(
                label()
                    .text(name.chars().next().map(String::from).unwrap_or_default())
                    .font_size(size * 0.45)
                    .font_weight(FontWeight::BOLD)
                    .color(p.key_text),
            )
            .into_element(),
    }
}
