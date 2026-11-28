//! Screens: the server list (home), account and settings.

use std::time::{SystemTime, UNIX_EPOCH};

use dl_core::{
    Settings, ThemePreference,
    distribution::{Edition, Origin, Server},
};
use freya::prelude::*;

use crate::{
    app::{Banners, ServerList, TOP_BAR, reload_servers, update_settings},
    boot,
    palette::Palette,
    widgets::{PrimaryButton, card, chip, page, section_title, setting_row, use_enter},
};

/// Home: the chosen server fills the window (banner + gradient),
/// the other servers sit in a row of image cards at the bottom.
#[derive(PartialEq)]
pub struct Home {
    pub p: Palette,
    pub reduce_motion: bool,
    pub servers: State<ServerList>,
    pub banners: State<Banners>,
    pub settings: State<Settings>,
    pub problem: State<Option<String>>,
}

impl Component for Home {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let (opacity, offset) = use_enter(self.reduce_motion);
        let servers = self.servers;
        let banners = self.banners;
        let settings = self.settings;
        let problem = self.problem;
        let list = servers.read().clone();
        let reload = EventHandler::new(move |_| reload_servers(servers, banners));

        let loaded = match list {
            ServerList::Ready(loaded) if !loaded.distribution.servers.is_empty() => loaded,
            other => {
                let (title, body, show_retry) = match other {
                    ServerList::Loading => ("서버 목록을 불러오는 중이에요…".to_owned(), None, false),
                    ServerList::NotConfigured => (
                        "이 런처에는 아직 서버가 설정되지 않았어요.".to_owned(),
                        Some("서버 관리자가 준비한 런처로 실행해 주세요. (관리자: 실행 파일 옆 launcher.json에 { \"distribution\": \"https://…/distribution.json\" }을 넣어 배포하세요.)".to_owned()),
                        false,
                    ),
                    ServerList::Ready(_) => ("이 런처에서 보여 줄 수 있는 서버가 없어요.".to_owned(), None, true),
                    ServerList::BadSource(m) | ServerList::Failed(m) => {
                        ("서버 목록을 불러오지 못했어요.".to_owned(), Some(m), true)
                    }
                };
                return rect()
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
                            .children(show_retry.then(|| {
                                rect().child(PrimaryButton {
                                    p,
                                    text: "다시 불러오기",
                                    enabled: true,
                                    on_press: reload.clone(),
                                })
                            })),
                    )
                    .into_element();
            }
        };

        let distribution = &loaded.distribution;
        let chosen = settings
            .read()
            .last_server
            .clone()
            .and_then(|id| distribution.servers.iter().position(|s| s.id == id))
            .unwrap_or(0);
        let server = distribution.servers[chosen].clone();
        let banner = banners.read().get(&server.id).cloned();
        let mut note = format!(
            "{} · {}",
            distribution.name.clone().unwrap_or_else(|| distribution.id.clone()),
            ago(loaded.fetched_at)
        );
        if loaded.stale_because.is_some() {
            note.push_str(" · 인터넷 연결이 안 돼 저장해 둔 목록이에요");
        }
        let skipped = (!distribution.skipped.is_empty()).then(|| {
            format!(
                "이 런처가 아직 모르는 종류라 숨긴 서버: {}",
                distribution.skipped.join(", ")
            )
        });

        rect()
            .width(Size::fill())
            .height(Size::fill())
            .background(p.bg)
            // 1) the chosen server's banner, or a soft gradient when it has none
            .child(backdrop(p, &server.id, banner, (1920., 1080.)))
            // 2) darken towards the bottom so text stays readable on any picture
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::fill())
                    .height(Size::fill())
                    .layer(2)
                    .background(
                        LinearGradient::new()
                            .angle(0.)
                            .stop((p.bg.with_a(190), 0.))
                            .stop((p.bg.with_a(90), 22.))
                            .stop((p.bg.with_a(150), 45.))
                            .stop((p.bg.with_a(225), 68.))
                            .stop((p.bg.with_a(255), 100.)),
                    ),
            )
            // 2b) and from the left, where the title sits
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::fill())
                    .height(Size::fill())
                    .layer(2)
                    .background(
                        LinearGradient::new()
                            .angle(270.)
                            .stop((p.bg.with_a(200), 0.))
                            .stop((p.bg.with_a(90), 40.))
                            .stop((p.bg.with_a(0), 70.)),
                    ),
            )
            // 3) content
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::fill())
                    .height(Size::fill())
                    .padding(Gaps::new(TOP_BAR, 44., 30., 44.))
                    .layer(3)
                    .content(Content::Flex)
                    .opacity(opacity)
                    .offset_y(offset)
                    .child(rect().height(Size::flex(1.)))
                    .child(hero(p, &server))
                    .child(
                        rect()
                            .width(Size::fill())
                            .horizontal()
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .margin(Gaps::new(26., 0., 10., 0.))
                            .child(
                                label()
                                    .text(skipped.map_or(note.clone(), |s| format!("{note} · {s}")))
                                    .font_size(12.)
                                    .color(p.muted)
                                    .width(Size::flex(1.)),
                            )
                            .child(TextButton {
                                p,
                                text: "다시 불러오기",
                                on_press: reload.clone(),
                            }),
                    )
                    .child(
                        rect()
                            .width(Size::fill())
                            .height(Size::px(150.))
                            .horizontal()
                            .content(Content::Flex)
                            .spacing(14.)
                            .children(distribution.servers.iter().take(4).map(|s| ServerCard {
                                p,
                                server: s.clone(),
                                banner: banners.read().get(&s.id).cloned(),
                                selected: s.id == server.id,
                                on_select: EventHandler::new({
                                    let id = s.id.clone();
                                    move |_| {
                                        let id = id.clone();
                                        update_settings(settings, problem, move |st| st.last_server = Some(id))
                                    }
                                }),
                            }))
                            .children(
                                (distribution.servers.len() < 4)
                                    .then(|| (distribution.servers.len()..4).map(|_| rect().width(Size::flex(1.))))
                                    .into_iter()
                                    .flatten(),
                            ),
                    ),
            )
            .into_element()
    }
}

/// Banner image (or gradient) filling its parent. `decode` caps the decoded size so a
/// 1600×900 banner does not stay in memory at full size for a small card.
fn backdrop(p: Palette, id: &str, banner: Option<bytes::Bytes>, decode: (f32, f32)) -> Element {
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

fn hero(p: Palette, server: &Server) -> impl IntoElement {
    let channel = &server.channels[server.default_channel];
    rect()
        .width(Size::fill())
        .spacing(12.)
        .child(
            label()
                .text(server.name.clone())
                .font_size(52.)
                .font_weight(FontWeight::BOLD)
                .color(p.text),
        )
        .child(
            rect()
                .horizontal()
                .spacing(8.)
                .child(chip(p, server.edition.label(), true))
                .child(chip(p, channel.name.clone(), false))
                .child(chip(p, server.address(), false)),
        )
        .children(
            server
                .description
                .clone()
                .map(|d| label().text(d).font_size(15.).color(p.text).max_width(Size::px(640.))),
        )
        .child(
            rect()
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(14.)
                .margin(Gaps::new(6., 0., 0., 0.))
                .child(PrimaryButton {
                    p,
                    text: "플레이",
                    enabled: false,
                    on_press: EventHandler::new(|_| {}),
                })
                .child(
                    label()
                        .text("게임 준비와 실행은 다음 단계(L2·L3)에서 만들어요.")
                        .font_size(12.5)
                        .color(p.muted),
                ),
        )
}

#[derive(PartialEq)]
struct ServerCard {
    p: Palette,
    server: Server,
    banner: Option<bytes::Bytes>,
    selected: bool,
    on_select: EventHandler<()>,
}

impl Component for ServerCard {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let p = self.p;
        let on_select = self.on_select.clone();
        let s = &self.server;
        let lift = if *hover.read() { 0 } else { 40 };
        rect()
            .width(Size::flex(1.))
            .height(Size::fill())
            .corner_radius(18.)
            .overflow(Overflow::Clip)
            .background(p.surface)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| on_select.call(()))
            .child(backdrop(p, &s.id, self.banner.clone(), (640., 360.)))
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::fill())
                    .height(Size::fill())
                    .layer(2)
                    .background(
                        LinearGradient::new()
                            .angle(0.)
                            .stop((p.bg.with_a(lift), 0.))
                            .stop((p.bg.with_a(230), 100.)),
                    ),
            )
            .child(
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::fill())
                    .height(Size::fill())
                    .padding(Gaps::new_all(16.))
                    .layer(3)
                    .content(Content::Flex)
                    .child(chip(p, s.edition.label(), s.edition == Edition::Java))
                    .child(rect().height(Size::flex(1.)))
                    .child(
                        label()
                            .text(s.name.clone())
                            .font_size(20.)
                            .font_weight(FontWeight::BOLD)
                            .color(p.text),
                    )
                    .child(label().text(s.address()).font_size(12.).color(p.muted)),
            )
            .children(self.selected.then(|| {
                rect()
                    .position(Position::new_absolute().top(0.).left(0.))
                    .width(Size::fill())
                    .height(Size::fill())
                    .layer(4)
                    .corner_radius(18.)
                    .border(Border::new().fill(p.key).width(2.))
            }))
    }
}

#[derive(PartialEq)]
struct TextButton {
    p: Palette,
    text: &'static str,
    on_press: EventHandler<()>,
}

impl Component for TextButton {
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

fn ago(fetched_at: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(fetched_at);
    match now.saturating_sub(fetched_at) {
        0..60 => "방금 받음".into(),
        s @ 60..3600 => format!("{}분 전에 받음", s / 60),
        s @ 3600..86400 => format!("{}시간 전에 받음", s / 3600),
        s => format!("{}일 전에 받음", s / 86400),
    }
}

#[derive(PartialEq)]
pub struct Account {
    pub p: Palette,
    pub reduce_motion: bool,
}

impl Component for Account {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let enter = use_enter(self.reduce_motion);
        page(
            p,
            enter,
            "계정",
            Some("Java 서버에 접속하려면 Microsoft 계정으로 로그인해요. Bedrock은 게임 안의 계정을 그대로 써요."),
            card(p).child(chip(
                p,
                "L1 후반에 만들어요 (Microsoft Entra 앱 등록이 먼저 필요해요)",
                true,
            )),
        )
    }
}

#[derive(PartialEq)]
pub struct SettingsPage {
    pub p: Palette,
    pub settings: State<Settings>,
    pub problem: State<Option<String>>,
}

impl Component for SettingsPage {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let settings = self.settings;
        let problem = self.problem;
        let current = settings.read().clone();
        let enter = use_enter(current.reduce_motion);
        let window = Platform::get().current_window();
        let scale = *window.scale_factor.read();

        let theme_button = move |value: ThemePreference, text: &'static str| {
            ButtonSegment::new()
                .selected(current.theme == value)
                .on_press(move |_| update_settings(settings, problem, |s| s.theme = value))
                .child(text)
        };
        let toggle = move |value: bool, apply: fn(&mut Settings, bool)| {
            Switch::new(WritableSetter::new(value, move |v: bool| {
                update_settings(settings, problem, |s| apply(s, v))
            }))
        };

        let source = match &boot().source {
            Ok(Some(source)) => {
                let by = match source.origin {
                    Origin::Environment => "개발용 환경 변수",
                    Origin::LauncherConfig => "launcher.json",
                    Origin::BuiltIn => "빌드에 포함",
                };
                format!("{} ({by})", source.location)
            }
            Ok(None) => "설정되지 않음".into(),
            Err(e) => format!("사용할 수 없음: {e}"),
        };
        let dirs = &boot().dirs;
        page(
            p,
            enter,
            "설정",
            None,
            rect()
                .width(Size::fill())
                .spacing(10.)
                .children(problem.read().clone().map(|msg| {
                    card(p).child(
                        label()
                            .text(format!("설정을 저장하거나 읽지 못했어요: {msg}"))
                            .color(p.danger),
                    )
                }))
                .child(section_title(p, "화면"))
                .child(setting_row(
                    p,
                    "테마",
                    "운영체제 설정을 따르거나 밝게·어둡게 고정해요.",
                    SegmentedButton::new()
                        .child(theme_button(ThemePreference::System, "시스템"))
                        .child(theme_button(ThemePreference::Light, "라이트"))
                        .child(theme_button(ThemePreference::Dark, "다크")),
                ))
                .child(setting_row(
                    p,
                    "애니메이션 줄이기",
                    "화면 전환 같은 움직임을 끄고 바로 바꿔요.",
                    toggle(current.reduce_motion, |s, v| s.reduce_motion = v),
                ))
                .child(setting_row(
                    p,
                    "움직이는 배경",
                    "홈 화면 배경이 커서를 따라 움직여요(배경 화면은 다음 단계에서 넣어요). 게임 중에는 늘 멈춰요.",
                    toggle(current.parallax_background, |s, v| s.parallax_background = v),
                ))
                .child(section_title(p, "게임"))
                .child(setting_row(
                    p,
                    "게임 중 런처 숨기기",
                    "게임이 실행되면 런처 창을 숨겨 자원을 아껴요.",
                    toggle(current.hide_while_playing, |s, v| s.hide_while_playing = v),
                ))
                .child(section_title(p, "정보"))
                .child(
                    card(p)
                        .spacing(6.)
                        .child(info_line(p, "서버 목록", source))
                        .child(info_line(p, "데이터 폴더", dirs.root().display().to_string()))
                        .child(info_line(p, "설정 파일", boot().store.path().display().to_string()))
                        .child(info_line(p, "버전", env!("CARGO_PKG_VERSION").to_owned()))
                        .child(info_line(p, "화면 배율", format!("{:.0}%", scale * 100.))),
                ),
        )
    }
}

fn info_line(p: Palette, name: &'static str, value: String) -> impl IntoElement {
    rect()
        .width(Size::fill())
        .horizontal()
        .content(Content::Flex)
        .spacing(12.)
        .child(label().text(name).color(p.muted).width(Size::px(90.)))
        .child(label().text(value).color(p.text).width(Size::flex(1.)))
}
