//! Home: the chosen server over its banner (name, status, MOTD, play), the notices down the
//! right side (a pressed card opens in place), and the server picker popup.

use bytes::Bytes;
use dl_core::{
    distribution::{Edition, Server},
    maintenance::Maintenance,
    notices::Notice,
};
use freya::{animation::*, elements::image::ImageHandle, prelude::*};

use crate::{
    play::PlayState,
    app::{AppState, Live, Notices, ServerList, TOP_BAR},
    palette::Palette,
    widgets::{PrimaryButton, card, chip, use_enter},
};

/// Image bytes with a cheap content fingerprint, so a changed image (a new slide, or a fresh
/// copy replacing the cached one) is told apart without comparing every byte on each render.
#[derive(Clone)]
pub struct Picture {
    id: u64,
    bytes: Bytes,
}

impl Picture {
    pub fn new(bytes: Bytes) -> Self {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let n = bytes.len();
        n.hash(&mut h);
        bytes[..n.min(4096)].hash(&mut h);
        bytes[n.saturating_sub(4096)..].hash(&mut h);
        Self { id: h.finish(), bytes }
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// What shows where there is no image (yet)
#[derive(Clone, PartialEq)]
pub enum Fallback {
    /// The accent gradient behind the pages
    Gradient,
    /// A server's first letter on a key-coloured tile, at this font size
    Letter(String, f32),
}

/// An image filling its parent that dissolves into the next one whenever it changes:
/// slide to slide, server to server, or the cached copy to a newer one from the web.
/// `decode` caps the decoded size so a large banner does not stay in memory at full size.
#[derive(PartialEq)]
pub struct FadeImage {
    pub p: Palette,
    pub picture: Option<Picture>,
    pub fallback: Fallback,
    pub decode: (f32, f32),
    pub reduce_motion: bool,
    /// A moving image (GIF, WebP) plays; false shows its first frame (hidden, game running,
    /// "움직임 줄이기")
    pub animate: bool,
}

/// Largest frame of a moving banner (Core E-017 recommends 1280×720)
const ANIMATED_MAX: (f32, f32) = (1280., 720.);

/// How long one image takes to dissolve into the next
const DISSOLVE_MS: u64 = 1200;

/// A decoded image ready to draw, with the fingerprint of the bytes it came from
#[derive(Clone)]
struct Decoded {
    id: u64,
    handle: ImageHandle,
    /// The source has more frames (played by `anim::Player` once it is on top)
    animated: Option<Bytes>,
}

/// The animation playing on the top layer
struct Playing {
    id: u64,
    player: crate::anim::Player,
}

/// How many decoded images one `FadeImage` keeps, so a slideshow does not decode again
const KEEP_DECODED: usize = 6;

type Layers = (Option<Decoded>, Option<Decoded>);

/// Puts `next` over what is showing now and starts the dissolve
fn show(mut layers: State<Layers>, mut anim: UseAnimation<AnimNum>, next: Option<Decoded>) {
    let shown = layers.peek().1.clone();
    layers.set((shown, next));
    anim.start();
}

impl Component for FadeImage {
    fn render(&self) -> impl IntoElement {
        let reduce = self.reduce_motion;
        let decode = self.decode;
        // (what was showing, what fades in over it). An image joins only once it is decoded,
        // so the dissolve never starts on an empty layer and then pops in.
        let layers = use_state(|| (None::<Decoded>, None::<Decoded>));
        let mut decoded = use_state(Vec::<Decoded>::new);
        let mut wanted = use_state(|| None::<u64>);
        let scope = use_hook(current_scope_id);
        // the frame now shown for a moving image on the top layer
        let mut live = use_state(|| None::<(u64, ImageHandle)>);
        let mut playing = use_state(|| None::<Playing>);
        let anim = use_animation(move |_| {
            AnimNum::new(0., 1.).time(if reduce { 1 } else { DISSOLVE_MS }).ease(Ease::InOut)
        });
        use_side_effect_with_deps(&self.picture, move |next| {
            let id = next.as_ref().map(|p| p.id);
            if *wanted.peek() != id {
                wanted.set(id);
            }
            if layers.peek().1.as_ref().map(|d| d.id) == id {
                return;
            }
            let Some(picture) = next.clone() else {
                return show(layers, anim, None);
            };
            if let Some(hit) = decoded.peek().iter().find(|d| d.id == picture.id).cloned() {
                return show(layers, anim, Some(hit));
            }
            // decoding a large banner can take a moment: do it first, then dissolve
            spawn_in_scope(
                async move {
                    let source = ImageSource::from((picture.id, picture.bytes.clone()));
                    let size = DecodeSize::new(decode.0.round() as u32, decode.1.round() as u32);
                    let Ok((image, bytes)) = source.load(Some(size), SamplingMode::default()).await else {
                        return;
                    };
                    let animated = crate::anim::is_animated(&picture.bytes).then(|| picture.bytes.clone());
                    let item = Decoded { id: picture.id, handle: ImageHandle::new(image, bytes), animated };
                    {
                        let mut list = decoded.write();
                        list.retain(|d| d.id != item.id);
                        list.push(item.clone());
                        if list.len() > KEEP_DECODED {
                            list.remove(0);
                        }
                    }
                    if *wanted.peek() == Some(item.id) {
                        show(layers, anim, Some(item));
                    }
                },
                scope,
            );
        });
        // play the top image if it moves; pause it (keeping the frame) when it should not
        let top = layers.read().1.as_ref().map(|d| (d.id, d.animated.clone()));
        let max = (decode.0.min(ANIMATED_MAX.0), decode.1.min(ANIMATED_MAX.1));
        use_side_effect_with_deps(&(top.as_ref().map(|t| t.0), self.animate), move |(id, animate)| {
            let current = playing.peek().as_ref().map(|p| p.id);
            if current.is_some() && current != *id {
                playing.set(None);
                live.set(None);
            }
            if let Some(p) = &*playing.peek() {
                p.player.set_paused(!*animate);
                return;
            }
            let Some((id, Some(bytes))) = layers.peek().1.as_ref().map(|d| (d.id, d.animated.clone())) else { return };
            if !*animate {
                return;
            }
            let (tx, mut rx) = futures_channel::mpsc::unbounded::<crate::anim::Frame>();
            let player = crate::anim::Player::start(bytes, (max.0.round() as u32, max.1.round() as u32), move |f| {
                tx.unbounded_send(f).is_ok()
            });
            playing.set(Some(Playing { id, player }));
            spawn_in_scope(
                async move {
                    use futures_util::StreamExt;
                    while let Some(frame) = rx.next().await {
                        let handle = ImageHandle::from_rgba(
                            frame.width,
                            frame.height,
                            frame.pixels,
                            freya::engine::prelude::AlphaType::Unpremul,
                        );
                        if let Some(handle) = handle {
                            live.set(Some((id, handle)));
                        }
                    }
                },
                scope,
            );
        });
        let (under, mut over) = layers.read().clone();
        if let (Some(o), Some((id, frame))) = (over.as_mut(), &*live.read())
            && o.id == *id
        {
            o.handle = frame.clone();
        }
        let running = *anim.is_running().read();
        let opacity = if *anim.has_run_yet().read() { anim.get().value() } else { 0. };
        let (p, fallback) = (self.p, self.fallback.clone());
        // `depth` keeps the old image below the incoming one. Nodes on the same layer are
        // painted in the order they were created, not in child order: when the old image's
        // node happened to be newer, it covered the dissolve and the swap showed as a cut at
        // the end. Layers also grow with nesting depth, so the old image goes down (-2) rather
        // than the new one up, which keeps both below the scrim drawn over the backdrop.
        let layer = move |picture: Option<Decoded>, opacity: f32, depth: i16| {
            let fill = rect()
                .position(Position::new_absolute().top(0.).left(0.))
                .width(Size::fill())
                .height(Size::fill())
                .layer(depth)
                .opacity(opacity)
                .overflow(Overflow::Clip);
            match (picture, &fallback) {
                (Some(pic), _) => fill
                    .child(
                        image(pic.handle)
                            .width(Size::fill())
                            .height(Size::fill())
                            .aspect_ratio(AspectRatio::Max)
                            .image_cover(ImageCover::Center),
                    )
                    .into_element(),
                (None, Fallback::Gradient) => fill
                    .background(
                        LinearGradient::new()
                            .angle(135.)
                            .stop((p.key_soft, 0.))
                            .stop((p.bg, 75.)),
                    )
                    .into_element(),
                (None, Fallback::Letter(text, size)) => fill
                    .background(p.key_soft)
                    .main_align(Alignment::Center)
                    .cross_align(Alignment::Center)
                    .child(
                        label()
                            .text(text.clone())
                            .font_size(*size)
                            .font_weight(FontWeight::BOLD)
                            .color(p.key_text),
                    )
                    .into_element(),
            }
        };
        rect()
            .width(Size::fill())
            .height(Size::fill())
            // the old image stays underneath only while the new one fades in
            .children((running || opacity < 1.).then(|| layer(under, 1., -2)))
            .child(layer(over, opacity, 0))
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
        // only a picture: its fills lie above the page's scroll area, so without this the
        // wheel would do nothing wherever the background shows
        .interactive(false)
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

/// Size of the server icon above its name
const ICON_SIZE: f32 = 96.;
/// Room kept for two MOTD lines, so the server status coming and going never moves anything
const MOTD_HEIGHT: f32 = 44.;
/// Fixed room under the play button for what Play is doing
const PROGRESS_HEIGHT: f32 = 62.;
const PROGRESS_WIDTH: f32 = 560.;

impl Component for Hero {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let server = &self.server;
        let reduce = state.settings.read().reduce_motion;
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
        let maintenance = state.maintenance_of(&server.id);
        let active = maintenance.as_ref().is_some_and(|(m, now)| m.is_active(*now));
        // the panel below says it all; the MOTD only repeats it
        let (dot, status_text, motd) = if active { (p.warn, "점검 중".to_owned(), vec![]) } else { (dot, status_text, motd) };
        let refresh = {
            let server = server.clone();
            move |_| state.refresh_live(&server)
        };

        rect()
            .width(Size::fill())
            .spacing(10.)
            // the icon sits above the name, on the same left edge
            .child(server_icon(
                p,
                &server.name,
                state.icons.read().get(&server.id).cloned(),
                ICON_SIZE,
                reduce,
                state.motion_allowed(),
            ))
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(14.)
                    .margin(Gaps::new(4., 0., 0., 0.))
                    .child(
                        label()
                            .text(server.name.clone())
                            .font_size(52.)
                            .font_weight(FontWeight::BOLD)
                            .color(p.text)
                            .max_lines(1),
                    )
                    .child(chip(p, server.players().label(), true)),
            )
            .children(
                server
                    .description
                    .clone()
                    .map(|d| label().text(d).font_size(14.).color(p.muted).max_width(Size::px(640.)).max_lines(2)),
            )
            // live status; pressing it pings the server again
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(8.)
                    .on_press(refresh)
                    .child(rect().width(Size::px(9.)).height(Size::px(9.)).corner_radius(5.).background(dot))
                    .child(label().text(status_text).font_size(13.5).color(p.text).max_lines(1)),
            )
            .children(maintenance.map(|(m, now)| maintenance_panel(p, &m, now)))
            .children((!active).then(|| {
                rect()
                    .width(Size::fill())
                    .height(Size::px(MOTD_HEIGHT))
                    .spacing(2.)
                    .children(motd.into_iter().take(2).map(|line| {
                        label().text(line).font_size(15.).color(p.text).max_lines(1).max_width(Size::px(640.))
                    }))
            }))
            .child(if bedrock_elsewhere {
                // D-L3: Bedrock only runs on Windows; elsewhere explain how to join.
                rect()
                    .spacing(6.)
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
                bedrock_area(p, self.state, server.clone(), self.live.clone())
            })
    }
}

/// What kind of maintenance, how long it still takes and why (Core SERVER_ADDONS §2.3)
fn maintenance_panel(p: Palette, m: &Maintenance, now: i64) -> Element {
    rect()
        .width(Size::px(PROGRESS_WIDTH))
        .spacing(6.)
        .padding(Gaps::new_symmetric(12., 16.))
        .corner_radius(14.)
        .background(p.surface.with_a(210))
        .child(label().text(m.title(now)).font_size(15.).font_weight(FontWeight::BOLD).color(p.warn).max_lines(1))
        .child(label().text(m.timing(now)).font_size(14.).font_weight(FontWeight::SEMI_BOLD).color(p.text).max_lines(1))
        .children(m.message.clone().map(|text| label().text(text).font_size(13.).color(p.text).max_lines(4)))
        .into_element()
}

/// Bedrock server on Windows (L4): Play puts the server into the game's Servers tab and opens
/// the official game; the panel below says what the player does next
fn bedrock_area(p: Palette, state: AppState, server: Server, live: Option<Live>) -> Element {
    let current = state.play.read().clone();
    let busy = current.busy();
    let cancel = state.play_cancel.read().clone();
    let server_version = match &live {
        Some(Live::Online(s)) => s.version.clone(),
        _ => None,
    };
    let on_play = {
        let server = server.clone();
        move |_| {
            crate::update_view::play(
                state,
                crate::update_view::Game::Bedrock {
                    name: server.name.clone(),
                    host: server.host.clone(),
                    port: server.port,
                    versions: crate::play::BedrockVersions::Exactly(server_version.clone()),
                },
            )
        }
    };
    rect()
        .width(Size::fill())
        .spacing(14.)
        .child(
            rect()
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(12.)
                .child(PlayButton {
                    p,
                    text: if busy { "준비 중…" } else { "플레이" },
                    enabled: !busy,
                    on_press: EventHandler::new(on_play),
                })
                .child(PickServerButton { p, state }),
        )
        .child(progress_panel(p, state, &server.id, &current, cancel))
        .into_element()
}

/// Play, server choice and the server's optional extras on one row; below it a panel of
/// fixed size that shows what Play is doing, so nothing around it moves (L2)
fn play_area(p: Palette, state: AppState, server: Server) -> Element {
    let current = state.play.read().clone();
    let busy = current.busy();
    let cancel = state.play_cancel.read().clone();
    let on_play = {
        let server = server.clone();
        move |_| crate::update_view::play(state, crate::update_view::Game::Java(Box::new(server.clone())))
    };
    let groups = state.options.read().get(&server.id).cloned().unwrap_or_default();
    let server_id = server.id.clone();
    let toggles = groups.into_iter().map(move |(g, on)| {
        let server_id = server.id.clone();
        let mut options = state.options;
        ToggleChip {
            p,
            text: g.name.clone(),
            on,
            on_press: EventHandler::new(move |_| {
                let game_dir = dl_core::game::GameDirs::new(&crate::boot().dirs).instance(&server_id);
                if dl_core::sync::set_group(&game_dir, &g.id, !on).is_ok()
                    && let Some(list) = options.write().get_mut(&server_id)
                    && let Some(entry) = list.iter_mut().find(|(x, _)| x.id == g.id)
                {
                    entry.1 = !on;
                }
            }),
        }
        .into_element()
    });
    let toggles: Vec<Element> = toggles.collect();
    // Java & Bedrock server: Bedrock players on Windows open the official game from here too
    let crossplay = cfg!(windows)
        .then(|| server.bedrock.clone())
        .flatten()
        .map(|(host, port)| (host, port, server.bedrock_versions.0.clone(), server.bedrock_versions.1.clone()));
    let server_name = server.name.clone();
    rect()
        .width(Size::fill())
        .spacing(14.)
        .child(
            rect()
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(12.)
                .child(PlayButton {
                    p,
                    text: if busy { "준비 중…" } else { "플레이" },
                    enabled: !busy,
                    on_press: EventHandler::new(on_play),
                })
                .child(PickServerButton { p, state })
                .children(crossplay.map(|(host, port, min, max)| {
                    let name = server_name.clone();
                    GlassButton {
                        p,
                        text: "Bedrock으로 플레이",
                        on_press: EventHandler::new(move |_| {
                            crate::update_view::play(
                                state,
                                crate::update_view::Game::Bedrock {
                                    name: name.clone(),
                                    host: host.clone(),
                                    port,
                                    versions: crate::play::BedrockVersions::Range(min.clone(), max.clone()),
                                },
                            )
                        }),
                    }
                    .into_element()
                }))
                .children((!toggles.is_empty()).then(|| {
                    rect().width(Size::px(1.)).height(Size::px(26.)).margin(Gaps::new_symmetric(0., 4.)).background(p.line).into_element()
                }))
                .children(toggles),
        )
        .child(progress_panel(p, state, &server_id, &current, cancel))
        .into_element()
}

/// What Play is doing, in a panel that always takes the same room (empty while idle)
fn progress_panel(
    p: Palette,
    state: AppState,
    server_id: &str,
    current: &PlayState,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Element {
    let saved = state.changes.read().get(server_id).cloned();
    let mut changes_open = state.changes_open;
    let changes_line = |saved: &dl_core::sync::SavedChanges, prefix: &str| {
        rect()
            .width(Size::fill())
            .horizontal()
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .spacing(8.)
            .on_press(move |_| changes_open.set(true))
            .child(
                label()
                    .text(format!("{prefix}{}", summarize(&saved.changes)))
                    .font_size(12.5)
                    .color(p.text)
                    .width(Size::flex(1.))
                    .max_lines(1)
                    .text_overflow(TextOverflow::Ellipsis),
            )
            .child(label().text(format!("{} · 자세히", ago(saved.at))).font_size(12.).color(p.key_text).max_lines(1))
            .into_element()
    };
    // (text, detail on the right, text colour, bar: None = no bar, Some(None) = working, Some(Some(f)) = done f)
    let (text, detail, color, bar): (String, Option<String>, Color, Option<Option<f32>>) = match current {
        PlayState::Idle => {
            // the reserved room stays empty, or quietly offers the last update of this server
            return rect()
                .width(Size::px(PROGRESS_WIDTH))
                .height(Size::px(PROGRESS_HEIGHT))
                .padding(Gaps::new(0., 10., 0., 16.))
                .main_align(Alignment::Center)
                .children(saved.as_ref().map(|s| changes_line(s, "최근 업데이트 · ")))
                .into_element();
        }
        PlayState::CheckingLauncher => ("런처 업데이트를 확인하는 중".into(), None, p.text, Some(None)),
        PlayState::Checking => ("서버 구성과 게임 파일을 확인하는 중".into(), None, p.text, Some(None)),
        PlayState::Downloading { done, total } => (
            "게임 파일을 받는 중".into(),
            Some(format!(
                "{} / {} MB · {}%",
                done >> 20,
                total >> 20,
                if *total > 0 { done * 100 / total } else { 0 }
            )),
            p.text,
            Some(Some(if *total > 0 { *done as f32 / *total as f32 } else { 0. })),
        ),
        PlayState::Syncing { done, total } => (
            "서버의 모드와 설정을 맞추는 중".into(),
            Some(format!("{done} / {total}")),
            p.text,
            Some(Some(if *total > 0 { *done as f32 / *total as f32 } else { 0. })),
        ),
        PlayState::Installing(name) => (format!("{name} 설치하는 중 (처음 한 번만, 1분쯤 걸려요)"), None, p.text, Some(None)),
        PlayState::SigningIn => ("로그인을 확인하는 중".into(), None, p.text, Some(None)),
        PlayState::Started => ("게임을 실행했어요. 곧 서버로 접속해요.".into(), None, p.key_text, Some(Some(1.))),
        PlayState::Waiting(t) => (t.clone(), None, p.key_text, None),
        PlayState::Failed(t) => (t.clone(), None, p.danger, None),
    };
    let busy = current.busy();
    let mut play = state.play;
    let action = if busy {
        GlassButton {
            p,
            text: "취소",
            on_press: EventHandler::new(move |_| cancel.store(true, std::sync::atomic::Ordering::Relaxed)),
        }
    } else {
        GlassButton { p, text: "닫기", on_press: EventHandler::new(move |_| play.set(PlayState::Idle)) }
    };
    rect()
        .width(Size::px(PROGRESS_WIDTH))
        .height(Size::px(PROGRESS_HEIGHT))
        .horizontal()
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(14.)
        .padding(Gaps::new(10., 10., 10., 16.))
        .corner_radius(14.)
        .background(p.glass_strong)
        .child(
            rect()
                .width(Size::flex(1.))
                .spacing(7.)
                .child(
                    rect()
                        .width(Size::fill())
                        .horizontal()
                        .content(Content::Flex)
                        .cross_align(Alignment::Center)
                        .spacing(10.)
                        .child(
                            label()
                                .text(text)
                                .font_size(13.)
                                .color(color)
                                .width(Size::flex(1.))
                                .max_lines(if bar.is_some() { 1 } else { 2 }),
                        )
                        .children(detail.map(|d| label().text(d).font_size(12.5).color(p.muted).max_lines(1))),
                )
                .children(match (current, &saved) {
                    // right after a sync that changed something: what changed, instead of a full bar
                    (PlayState::Started | PlayState::Waiting(_), Some(s)) if just_now(s.at) => Some(changes_line(s, "바뀐 것 · ")),
                    _ => bar.map(|fraction| ProgressBar { p, fraction }.into_element()),
                }),
        )
        .child(action)
        .into_element()
}

/// "Sodium 0.6.1 → 0.6.2 외 2개"
fn summarize(c: &dl_core::sync::Changes) -> String {
    let total = c.updated.len() + c.added.len() + c.removed.len();
    let first = if let Some(u) = c.updated.first() {
        match (&u.from, &u.to) {
            (Some(a), Some(b)) => format!("{} {a} → {b}", u.name),
            _ => format!("{} 업데이트", u.name),
        }
    } else if let Some(a) = c.added.first() {
        format!("{} 추가", a.name)
    } else if let Some(r) = c.removed.first() {
        format!("{} 제거", r.name)
    } else {
        return format!("내 파일 {}개를 보관 폴더로 옮겼어요", c.kept_aside.len());
    };
    if total > 1 { format!("{first} 외 {}개", total - 1) } else { first }
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn just_now(at: u64) -> bool {
    now_secs().saturating_sub(at) < 10 * 60
}

pub(crate) fn ago(at: u64) -> String {
    let s = now_secs().saturating_sub(at);
    match s {
        0..60 => "방금".into(),
        60..3600 => format!("{}분 전", s / 60),
        3600..86_400 => format!("{}시간 전", s / 3600),
        _ => format!("{}일 전", s / 86_400),
    }
}

/// What the last sync of the chosen server changed, in full
#[derive(PartialEq)]
pub struct ChangesModal {
    pub p: Palette,
    pub state: AppState,
}

impl Component for ChangesModal {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let (opacity, offset) = use_enter(state.settings.read().reduce_motion);
        let mut open = state.changes_open;
        let server = state.chosen();
        let saved = server.as_ref().and_then(|s| state.changes.read().get(&s.id).cloned());
        let section = |title: &'static str, rows: Vec<(String, String)>| {
            (!rows.is_empty()).then(|| {
                rect()
                    .width(Size::fill())
                    .spacing(6.)
                    .child(label().text(format!("{title} {}", rows.len())).font_size(13.).font_weight(FontWeight::SEMI_BOLD).color(p.muted))
                    .children(rows.into_iter().map(|(name, detail)| {
                        rect()
                            .width(Size::fill())
                            .horizontal()
                            .content(Content::Flex)
                            .spacing(10.)
                            .padding(Gaps::new_symmetric(8., 12.))
                            .corner_radius(10.)
                            .background(p.surface_2)
                            .child(label().text(name).color(p.text).width(Size::flex(1.)).max_lines(1))
                            .child(label().text(detail).font_size(12.5).color(p.muted).max_lines(1))
                            .into_element()
                    }))
                    .into_element()
            })
        };
        let version = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".into());
        let body: Vec<Element> = match &saved {
            None => vec![label().text("아직 바뀐 내용이 없어요.").color(p.muted).into_element()],
            Some(s) => {
                let c = &s.changes;
                [
                    section("업데이트", c.updated.iter().map(|u| (u.name.clone(), format!("{} → {}", version(&u.from), version(&u.to)))).collect()),
                    section("추가", c.added.iter().map(|a| (a.name.clone(), a.to.clone().unwrap_or_default())).collect()),
                    section("제거", c.removed.iter().map(|r| (r.name.clone(), r.from.clone().unwrap_or_default())).collect()),
                    section("보관 폴더로 옮긴 내 파일", c.kept_aside.iter().map(|k| (k.clone(), String::new())).collect()),
                ]
                .into_iter()
                .flatten()
                .collect()
            }
        };
        let kept = saved.as_ref().is_some_and(|s| !s.changes.kept_aside.is_empty());
        let server_id = server.as_ref().map(|s| s.id.clone()).unwrap_or_default();
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(crate::app::LAYER_POPUP)
            .background(p.bg.with_a(170))
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .on_press(move |_| open.set(false))
            .child(
                rect()
                    .width(Size::px(560.))
                    .max_height(Size::percent(80.))
                    .corner_radius(22.)
                    .background(p.surface)
                    .padding(Gaps::new_all(20.))
                    .spacing(14.)
                    .opacity(opacity)
                    .offset_y(offset)
                    .on_press(|e: Event<PressEventData>| e.stop_propagation())
                    .child(
                        rect()
                            .width(Size::fill())
                            .horizontal()
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .spacing(8.)
                            .child(
                                rect()
                                    .width(Size::flex(1.))
                                    .spacing(2.)
                                    .child(label().text("바뀐 내용").font_size(20.).font_weight(FontWeight::BOLD).color(p.text))
                                    .children(saved.as_ref().map(|s| {
                                        label()
                                            .text(format!("{} · 서버 관리자가 바꾼 모드와 설정", ago(s.at)))
                                            .font_size(12.5)
                                            .color(p.muted)
                                    })),
                            )
                            .children(kept.then(|| {
                                GlassButton {
                                    p,
                                    text: "보관 폴더 열기",
                                    on_press: EventHandler::new(move |_| {
                                        let game = dl_core::game::GameDirs::new(&crate::boot().dirs).instance(&server_id);
                                        crate::app::open_folder(&dl_core::sync::kept_dir(&game));
                                    }),
                                }
                                .into_element()
                            }))
                            .child(GlassButton { p, text: "닫기", on_press: EventHandler::new(move |_| open.set(false)) }),
                    )
                    .child(ScrollView::new().width(Size::fill()).max_height(Size::px(440.)).child(rect().width(Size::fill()).spacing(14.).children(body))),
            )
    }
}

/// A thin bar: filled to `fraction`, or a moving segment while the amount is unknown
#[derive(PartialEq)]
pub(crate) struct ProgressBar {
    pub p: Palette,
    pub fraction: Option<f32>,
}

impl Component for ProgressBar {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let working = use_animation(|conf| {
            conf.on_finish(OnFinish::restart());
            AnimNum::new(0., 1.).time(1300).ease(Ease::InOut)
        });
        // runs only while the amount is unknown, and stops with it
        use_side_effect_with_deps(&self.fraction.is_none(), move |unknown| {
            let mut working = working;
            if *unknown {
                working.start();
            } else {
                working.reset();
            }
        });
        let target = self.fraction.unwrap_or(0.).clamp(0., 1.);
        let filled = use_animation_transition(target, |from: f32, to: f32| AnimNum::new(from, to).time(300).ease(Ease::Out));
        let (start, width) = match self.fraction {
            Some(_) => (0., filled.get().value() * 100.),
            None => {
                // a segment 30% wide sweeping from off the left edge to off the right edge
                let left = working.get().value() * 130. - 30.;
                let start = left.max(0.);
                (start, (left + 30.).min(100.) - start)
            }
        };
        rect()
            .width(Size::fill())
            .height(Size::px(6.))
            .corner_radius(3.)
            .overflow(Overflow::Clip)
            .background(p.line)
            .horizontal()
            .child(rect().width(Size::percent(start)).height(Size::fill()))
            .child(rect().width(Size::percent(width.max(0.))).height(Size::fill()).corner_radius(3.).background(p.key))
    }
}

/// The big play button; its width does not change with its text
#[derive(PartialEq)]
struct PlayButton {
    p: Palette,
    text: &'static str,
    enabled: bool,
    on_press: EventHandler<()>,
}

impl Component for PlayButton {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let on_press = self.on_press.clone();
        let enabled = self.enabled;
        let p = self.p;
        rect()
            .width(Size::px(150.))
            .height(Size::px(48.))
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .corner_radius(14.)
            .background(if !enabled {
                p.surface_2
            } else if *hover.read() {
                p.key_hover
            } else {
                p.key
            })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| {
                if enabled {
                    on_press.call(())
                }
            })
            .child(
                label()
                    .text(self.text)
                    .font_size(16.)
                    .font_weight(FontWeight::BOLD)
                    .color(if enabled { p.on_key } else { p.muted })
                    .max_lines(1),
            )
    }
}

/// An optional extra of the server (e.g. shaders) with an on/off switch
#[derive(PartialEq)]
struct ToggleChip {
    p: Palette,
    text: String,
    on: bool,
    on_press: EventHandler<()>,
}

impl Component for ToggleChip {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let p = self.p;
        let on = self.on;
        let on_press = self.on_press.clone();
        rect()
            .height(Size::px(48.))
            .horizontal()
            .cross_align(Alignment::Center)
            .spacing(10.)
            .padding(Gaps::new_symmetric(0., 14.))
            .corner_radius(14.)
            .background(if *hover.read() { p.glass_strong } else { p.glass })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| on_press.call(()))
            .child(label().text(self.text.clone()).font_weight(FontWeight::SEMI_BOLD).color(p.text).max_lines(1))
            .child(
                rect()
                    .width(Size::px(36.))
                    .height(Size::px(20.))
                    .corner_radius(10.)
                    .padding(Gaps::new_all(3.))
                    .horizontal()
                    .main_align(if on { Alignment::End } else { Alignment::Start })
                    .background(if on { p.key } else { p.line })
                    .child(
                        rect()
                            .width(Size::px(14.))
                            .height(Size::px(14.))
                            .corner_radius(7.)
                            .background(if on { p.on_key } else { p.text }),
                    ),
            )
    }
}

/// Notice list width, and its width while a notice is open
const PANEL_WIDTH: f32 = 340.;
const PANEL_OPEN_WIDTH: f32 = 480.;
/// Card thumbnail height, and the title and date below it
const THUMB_HEIGHT: f32 = 150.;
const CARD_TEXT_HEIGHT: f32 = 62.;
const CARD_GAP: f32 = 12.;

/// A card's height: a notice without a thumbnail is only its title and date
fn card_height(notice: &Notice) -> f32 {
    CARD_TEXT_HEIGHT + if notice.image.is_some() { THUMB_HEIGHT } else { 0. }
}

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
            let images = state.notice_images.read().clone();
            let mut next_top = y;
            ScrollView::new_controlled(scroll)
                .width(Size::fill())
                .height(Size::flex(1.))
                .show_scrollbar(false)
                .spacing(CARD_GAP)
                .children(items.into_iter().map(move |notice| {
                    let height = card_height(&notice);
                    let fade = height * 0.6;
                    let top = next_top;
                    next_top += height + CARD_GAP;
                    let above = ((top + fade) / fade).clamp(0., 1.);
                    let below = ((view - top - height + fade) / fade).clamp(0., 1.);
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

/// A notice in the list: its thumbnail, if it has one, and the title.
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
            .height(Size::px(card_height(&self.notice)))
            .corner_radius(16.)
            .overflow(Overflow::Clip)
            .opacity(self.opacity)
            .background(if *hover.read() { p.glass_strong } else { p.glass })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| state.open(notice.clone()))
            .children(thumbnail(p, &self.notice, self.thumb.clone(), THUMB_HEIGHT))
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::px(CARD_TEXT_HEIGHT))
                    .horizontal()
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .padding(Gaps::new(10., 14., 10., 14.))
                    .spacing(8.)
                    .child(
                        rect()
                            .width(Size::flex(1.))
                            .spacing(3.)
                            .child(
                                label()
                                    .text(self.notice.title.clone())
                                    .font_weight(FontWeight::SEMI_BOLD)
                                    .color(p.text)
                                    .width(Size::fill())
                                    .max_lines(1)
                                    .text_overflow(TextOverflow::Ellipsis),
                            )
                            .child(label().text(date.unwrap_or_default()).font_size(12.).color(p.muted).max_lines(1)),
                    )
                    .children(pin_without_thumbnail(p, &self.notice)),
            )
    }
}

/// The pin mark of a notice that has no thumbnail to put it on
fn pin_without_thumbnail(p: Palette, notice: &Notice) -> Option<Element> {
    (notice.pinned && notice.image.is_none()).then(|| chip(p, "고정", true).into_element())
}

/// The notice's thumbnail with the pin mark; a plain tile until it has loaded. `None` for a
/// notice without one: an empty tile would say nothing.
fn thumbnail(p: Palette, notice: &Notice, bytes: Option<Bytes>, height: f32) -> Option<Element> {
    let key = notice.image.as_ref()?.to_string();
    let tile = rect()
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
        }));
    Some(tile.into_element())
}

/// Above everything a notice's body nests (pictures, lists, links), below the pop-ups
const CLOSE_LAYER: i16 = 60;
/// Width the close button takes from a title beside it
const CLOSE_ROOM: f32 = 56.;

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
        // without a picture on top, the title shares its line with the close button
        let beside_close = if notice.image.is_some() { 0. } else { CLOSE_ROOM };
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
                        .children(thumbnail(p, notice, thumb, 200.))
                        .child(
                            rect()
                                .width(Size::fill())
                                .padding(Gaps::new(16., 22., 24., 22.))
                                .spacing(12.)
                                .child(
                                    rect()
                                        .width(Size::fill())
                                        .padding(Gaps::new(0., beside_close, 0., 0.))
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
                                        }))
                                        .children(pin_without_thumbnail(p, notice)),
                                )
                                .child(crate::notice_view::doc_body(p, &self.open, &images)),
                        ),
                ),
            )
            // close stays in the corner while the body scrolls, above whatever passes under it
            .child(
                rect()
                    .position(Position::new_absolute().top(12.).right(12.))
                    .layer(CLOSE_LAYER)
                    .corner_radius(8.)
                    .background(p.surface)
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
            .height(Size::px(48.))
            .main_align(Alignment::Center)
            .padding(Gaps::new_symmetric(0., 20.))
            .corner_radius(14.)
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
            .child(label().text(self.text).font_size(12.5).color(p.text).max_lines(1))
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
            .layer(crate::app::LAYER_POPUP)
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
        let (dot, status) = match state.maintenance_of(&self.server.id) {
            Some((m, now)) if m.is_active(now) => (p.warn, m.short(now)),
            _ => (dot, status),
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
            .child(server_icon(
                p,
                &s.name,
                state.icons.read().get(&s.id).cloned(),
                40.,
                state.settings.read().reduce_motion,
                state.motion_allowed(),
            ))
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

/// The chosen server's background slide behind every page, dissolving into the next one
/// (MANIFEST_V1 §7.8)
pub fn backdrop(p: Palette, banner: Option<Bytes>, reduce_motion: bool, animate: bool) -> Element {
    rect()
        .position(Position::new_absolute().top(0.).left(0.))
        .width(Size::fill())
        .height(Size::fill())
        .layer(1)
        .interactive(false)
        .child(FadeImage {
            p,
            picture: banner.map(Picture::new),
            fallback: Fallback::Gradient,
            decode: (1920., 1080.),
            reduce_motion,
            animate: animate && !reduce_motion,
        })
        .into_element()
}

/// A server icon (or its first letter on a key-coloured tile); a newer icon fades in
pub fn server_icon(p: Palette, name: &str, icon: Option<Bytes>, size: f32, reduce_motion: bool, animate: bool) -> Element {
    rect()
        .width(Size::px(size))
        .height(Size::px(size))
        .corner_radius(size * 0.24)
        .overflow(Overflow::Clip)
        .child(FadeImage {
            p,
            picture: icon.map(Picture::new),
            fallback: Fallback::Letter(name.chars().next().map(String::from).unwrap_or_default(), size * 0.45),
            decode: (size * 2., size * 2.),
            reduce_motion,
            animate: animate && !reduce_motion,
        })
        .into_element()
}
