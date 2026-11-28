//! L0 UI spike (Freya): the same screen as spikes/tauri-svelte, used only to
//! compare stacks (start time, memory, size, look). Not product code.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{sync::OnceLock, time::Duration};

use freya::{animation::*, prelude::*};

/// Motion test mode (env `DL_SPIKE_MOTION=1`): a large background image drifts
/// back and forth like a parallax background and the server cards pulse, so the
/// cost of continuous animation can be measured.
fn motion() -> bool {
    static MOTION: OnceLock<bool> = OnceLock::new();
    *MOTION.get_or_init(|| std::env::var_os("DL_SPIKE_MOTION").is_some())
}

static BG_IMAGE: &[u8] = include_bytes!("../../assets/bg.png");

#[derive(PartialEq)]
struct MotionBg;

impl Component for MotionBg {
    fn render(&self) -> impl IntoElement {
        let anim = use_animation(|conf| {
            conf.on_creation(OnCreation::Run);
            conf.on_finish(OnFinish::reverse());
            AnimNum::new(-80., 0.).time(4000).ease(Ease::InOut)
        });
        let x = anim.get().value();
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .overflow(Overflow::Clip)
            .child(
                ImageViewer::new(BG_IMAGE)
                    .width(Size::px(1500.))
                    .height(Size::px(940.))
                    .offset_x(x)
                    .opacity(0.55),
            )
    }
}

const BG: (u8, u8, u8) = (18, 20, 17);
const SIDEBAR: (u8, u8, u8) = (23, 26, 22);
const SURFACE: (u8, u8, u8) = (30, 34, 28);
const SURFACE_2: (u8, u8, u8) = (40, 45, 37);
const TEXT: (u8, u8, u8) = (236, 237, 231);
const MUTED: (u8, u8, u8) = (163, 169, 156);
const KEY: (u8, u8, u8) = (143, 192, 112);
const KEY_SOFT: (u8, u8, u8) = (38, 51, 30);
const ON_KEY: (u8, u8, u8) = (20, 30, 14);

fn main() {
    launch(
        LaunchConfig::new().with_window(
            WindowConfig::new(app)
                .with_title("Dot Launcher — Freya spike")
                .with_size(1100., 700.)
                .with_min_size(860., 560.)
                .with_background(BG),
        ),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Idle,
    Running(u32),
    Done,
}

fn app() -> impl IntoElement {
    let page = use_state(|| 0usize);
    let job = use_state(|| Job::Idle);

    let start = move |_| {
        let mut job = job;
        if matches!(*job.read(), Job::Running(_)) {
            return;
        }
        job.set(Job::Running(0));
        spawn(async move {
            let mut job = job;
            for step in 1..=100u32 {
                futures_timer::Delay::new(Duration::from_millis(60)).await;
                if !matches!(*job.read(), Job::Running(_)) {
                    return;
                }
                job.set(if step == 100 { Job::Done } else { Job::Running(step) });
            }
        });
    };

    rect()
        .width(Size::fill())
        .height(Size::fill())
        .horizontal()
        .background(BG)
        .color(TEXT)
        .font_size(14.)
        .child(sidebar(page))
        .child(
            rect()
                .width(Size::fill())
                .height(Size::fill())
                .content(Content::Flex)
                .children(motion().then_some(MotionBg))
                .child(
                    rect()
                        .width(Size::fill())
                        .height(Size::flex(1.))
                        .padding(Gaps::new_all(28.))
                        .spacing(22.)
                        .child(hero(start))
                        .child(label().text("서버").font_size(13.).color(MUTED).font_weight(FontWeight::SEMI_BOLD))
                        .child(
                            rect()
                                .horizontal()
                                .width(Size::fill())
                                .spacing(14.)
                                .content(Content::Flex)
                                .child(ServerCard { name: "도트 야생", sub: "Java 1.21.1 · Fabric", edition: "Java", players: "12 / 50" })
                                .child(ServerCard { name: "도트 마을", sub: "Bedrock 1.26.66", edition: "Bedrock", players: "4 / 30" })
                                .child(AddCard),
                        )
                        .child(label().text(format!("선택한 메뉴: {}", ["홈", "서버", "인스턴스", "콘텐츠", "계정", "설정"][*page.read()])).color(MUTED)),
                )
                .child(task_bar(job)),
        )
}

fn sidebar(page: State<usize>) -> impl IntoElement {
    let items = ["홈", "서버", "인스턴스", "콘텐츠"];
    rect()
        .width(Size::px(220.))
        .height(Size::fill())
        .background(SIDEBAR)
        .padding(Gaps::new(22., 14., 18., 14.))
        .content(Content::Flex)
        .child(
            rect()
                .horizontal()
                .cross_align(Alignment::End)
                .padding(Gaps::new(0., 10., 22., 10.))
                .child(label().text("dot").font_size(24.).font_weight(FontWeight::BOLD))
                .child(rect().width(Size::px(7.)).height(Size::px(7.)).corner_radius(4.).background(KEY).margin(Gaps::new(0., 0., 6., 2.))),
        )
        .child(
            rect()
                .width(Size::fill())
                .height(Size::flex(1.))
                .spacing(4.)
                .children(items.iter().enumerate().map(|(i, name)| NavItem { index: i, name, page })),
        )
        .child(
            rect()
                .width(Size::fill())
                .spacing(4.)
                .child(NavItem { index: 4, name: "계정", page })
                .child(NavItem { index: 5, name: "설정", page }),
        )
}

#[derive(PartialEq)]
struct NavItem {
    index: usize,
    name: &'static str,
    page: State<usize>,
}

impl Component for NavItem {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let mut page = self.page;
        let index = self.index;
        let active = *page.read() == index;
        let bg: Color = if active {
            KEY_SOFT.into()
        } else if *hover.read() {
            SURFACE.into()
        } else {
            SIDEBAR.into()
        };
        rect()
            .width(Size::fill())
            .padding(Gaps::new_symmetric(10., 12.))
            .corner_radius(10.)
            .background(bg)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| page.set(index))
            .child(
                label()
                    .text(self.name)
                    .color(if active { KEY } else { TEXT })
                    .font_weight(if active { FontWeight::SEMI_BOLD } else { FontWeight::NORMAL }),
            )
    }
}

fn hero(start: impl Fn(Event<PressEventData>) + 'static) -> impl IntoElement {
    rect()
        .width(Size::fill())
        .height(Size::px(220.))
        .corner_radius(24.)
        .background(if motion() { Color::from((30, 34, 28, 0.72)) } else { SURFACE.into() })
        .padding(Gaps::new_all(28.))
        .content(Content::Flex)
        .child(
            rect()
                .height(Size::flex(1.))
                .spacing(8.)
                .child(label().text("최근 플레이").color(MUTED).font_size(13.))
                .child(label().text("도트 야생").font_size(34.).font_weight(FontWeight::BOLD))
                .child(
                    rect()
                        .horizontal()
                        .spacing(8.)
                        .child(chip("Java 1.21.1", true))
                        .child(chip("Fabric 0.16.9", false))
                        .child(chip("접속 12 / 50", false)),
                ),
        )
        .child(
            rect()
                .horizontal()
                .width(Size::fill())
                .main_align(Alignment::End)
                .child(PlayButton { on_play: EventHandler::new(start) }),
        )
}

fn chip(text: &'static str, key: bool) -> impl IntoElement {
    rect()
        .padding(Gaps::new_symmetric(4., 10.))
        .corner_radius(99.)
        .background(if key { KEY_SOFT } else { SURFACE_2 })
        .child(label().text(text).font_size(12.5).color(if key { KEY } else { MUTED }))
}

#[derive(PartialEq)]
struct PlayButton {
    on_play: EventHandler<Event<PressEventData>>,
}

impl Component for PlayButton {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let on_play = self.on_play.clone();
        rect()
            .padding(Gaps::new_symmetric(14., 34.))
            .corner_radius(14.)
            .background(if *hover.read() { (160, 207, 128) } else { KEY })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |e| on_play.call(e))
            .child(label().text("\u{25B6}\u{FE0E}  플레이").color(ON_KEY).font_size(17.).font_weight(FontWeight::BOLD))
    }
}

#[derive(PartialEq)]
struct ServerCard {
    name: &'static str,
    sub: &'static str,
    edition: &'static str,
    players: &'static str,
}

impl Component for ServerCard {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let pulse = use_animation(|conf| {
            if motion() {
                conf.on_creation(OnCreation::Run);
                conf.on_finish(OnFinish::reverse());
            }
            AnimNum::new(1., 0.6).time(1200).ease(Ease::InOut)
        });
        let opacity = if motion() { pulse.get().value() } else { 1. };
        rect()
            .width(Size::flex(1.))
            .height(Size::px(150.))
            .corner_radius(18.)
            .opacity(opacity)
            .background(if *hover.read() { SURFACE_2 } else { SURFACE })
            .padding(Gaps::new_all(20.))
            .spacing(6.)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .child(chip(self.edition, self.edition == "Java"))
            .child(label().text(self.name).font_size(20.).font_weight(FontWeight::BOLD).margin(Gaps::new(8., 0., 0., 0.)))
            .child(label().text(self.sub).color(MUTED))
            .child(label().text(format!("접속 {}", self.players)).color(MUTED).font_size(12.5))
    }
}

#[derive(PartialEq)]
struct AddCard;

impl Component for AddCard {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        rect()
            .width(Size::flex(1.))
            .height(Size::px(150.))
            .corner_radius(18.)
            .background(if *hover.read() { SURFACE } else { BG })
            .border(Border::new().fill(SURFACE_2).width(2.))
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .child(label().text("+ 배포 주소 추가").color(MUTED))
    }
}

fn task_bar(job: State<Job>) -> impl IntoElement {
    let state = *job.read();
    let (text, pct) = match state {
        Job::Idle => ("대기 중".to_string(), 0u32),
        Job::Running(p) => (format!("모드 {}/30 받는 중 · 3.2MB/s", p * 30 / 100), p),
        Job::Done => ("준비 완료 — 게임을 실행합니다".to_string(), 100),
    };
    rect()
        .width(Size::fill())
        .height(Size::px(56.))
        .background(SIDEBAR)
        .padding(Gaps::new_symmetric(0., 28.))
        .horizontal()
        .cross_align(Alignment::Center)
        .spacing(16.)
        .content(Content::Flex)
        .child(
            rect()
                .width(Size::flex(1.))
                .height(Size::px(6.))
                .corner_radius(3.)
                .background(SURFACE_2)
                .child(rect().width(Size::percent(pct as f32)).height(Size::fill()).corner_radius(3.).background(KEY)),
        )
        .child(label().text(text).color(MUTED).width(Size::px(260.)))
}
