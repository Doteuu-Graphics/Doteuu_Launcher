//! Screens: the server list (home), account and settings.

use std::time::{SystemTime, UNIX_EPOCH};

use dl_core::{
    Settings, ThemePreference,
    distribution::{Origin, Server},
};
use freya::prelude::*;

use crate::{
    app::{ServerList, reload_servers, update_settings},
    boot,
    palette::Palette,
    widgets::{PrimaryButton, card, chip, page, section_title, setting_row, use_enter},
};

#[derive(PartialEq)]
pub struct Home {
    pub p: Palette,
    pub reduce_motion: bool,
    pub servers: State<ServerList>,
    pub settings: State<Settings>,
    pub problem: State<Option<String>>,
}

impl Component for Home {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let enter = use_enter(self.reduce_motion);
        let servers = self.servers;
        let settings = self.settings;
        let problem = self.problem;
        let selected = settings.read().last_server.clone();
        let list = servers.read().clone();

        let retry = PrimaryButton {
            p,
            text: "다시 불러오기",
            enabled: !matches!(list, ServerList::Loading),
            on_press: EventHandler::new(move |_| reload_servers(servers)),
        };

        let body = match list {
            ServerList::Loading => card(p).child(label().text("서버 목록을 불러오는 중이에요…").color(p.muted)).into_element(),
            ServerList::NotConfigured => card(p)
                .child(label().text("이 런처에는 아직 서버가 설정되지 않았어요.").font_weight(FontWeight::SEMI_BOLD).color(p.text))
                .child(
                    label()
                        .text("서버 관리자가 정해 준 런처로 실행해 주세요. (관리자 안내: 실행 파일 옆 launcher.json에 { \"distribution\": \"https://…/distribution.json\" }을 넣어 배포하세요.)")
                        .font_size(12.5)
                        .color(p.muted),
                )
                .into_element(),
            ServerList::BadSource(message) | ServerList::Failed(message) => card(p)
                .child(label().text("서버 목록을 불러오지 못했어요.").font_weight(FontWeight::SEMI_BOLD).color(p.danger))
                .child(label().text(message).font_size(12.5).color(p.muted))
                .child(rect().child(retry))
                .into_element(),
            ServerList::Ready(loaded) => {
                let distribution = loaded.distribution;
                let chosen = selected
                    .clone()
                    .and_then(|id| distribution.servers.iter().position(|s| s.id == id))
                    .unwrap_or(0);
                let title = distribution.name.clone().unwrap_or_else(|| distribution.id.clone());
                let mut note = format!("{} · {}", title, ago(loaded.fetched_at));
                if loaded.stale_because.is_some() {
                    note.push_str(" · 인터넷 연결이 안 돼 저장해 둔 목록을 보여 주고 있어요");
                }
                rect()
                    .width(Size::fill())
                    .spacing(16.)
                    .child(
                        rect()
                            .width(Size::fill())
                            .horizontal()
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .child(label().text(note).font_size(12.5).color(p.muted).width(Size::flex(1.)))
                            .child(retry),
                    )
                    .children(distribution.servers.get(chosen).cloned().map(|server| hero(p, server)))
                    .children((!distribution.skipped.is_empty()).then(|| {
                        label()
                            .text(format!(
                                "이 런처가 아직 모르는 종류라 숨긴 서버: {}",
                                distribution.skipped.join(", ")
                            ))
                            .font_size(12.5)
                            .color(p.muted)
                    }))
                    .child(section_title(p, "서버 목록"))
                    .children(distribution.servers.chunks(3).map(|row| {
                        rect()
                            .width(Size::fill())
                            .horizontal()
                            .content(Content::Flex)
                            .spacing(14.)
                            .children(row.iter().map(|server| ServerCard {
                                p,
                                server: server.clone(),
                                selected: distribution.servers[chosen].id == server.id,
                                on_select: EventHandler::new({
                                    let id = server.id.clone();
                                    move |_| {
                                        let id = id.clone();
                                        update_settings(settings, problem, move |s| s.last_server = Some(id))
                                    }
                                }),
                            }))
                            .children((row.len() < 3).then(|| {
                                (row.len()..3).map(|_| rect().width(Size::flex(1.)))
                            }).into_iter().flatten())
                    }))
                    .into_element()
            }
        };

        page(
            p,
            enter,
            "서버",
            Some("관리자가 준비한 서버 중 하나를 골라 바로 접속해요."),
            body,
        )
    }
}

fn hero(p: Palette, server: Server) -> impl IntoElement {
    let channel = &server.channels[server.default_channel];
    rect()
        .width(Size::fill())
        .corner_radius(24.)
        .background(p.surface)
        .padding(Gaps::new_all(26.))
        .spacing(10.)
        .child(
            label()
                .text(server.name.clone())
                .font_size(30.)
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
        .children(server.description.clone().map(|d| label().text(d).color(p.muted)))
        .child(
            rect()
                .width(Size::fill())
                .horizontal()
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .margin(Gaps::new(8., 0., 0., 0.))
                .child(
                    label()
                        .text("게임 준비와 실행은 다음 단계(L2·L3)에서 만들어요.")
                        .font_size(12.5)
                        .color(p.muted)
                        .width(Size::flex(1.)),
                )
                .child(PrimaryButton {
                    p,
                    text: "플레이",
                    enabled: false,
                    on_press: EventHandler::new(|_| {}),
                }),
        )
}

#[derive(PartialEq)]
struct ServerCard {
    p: Palette,
    server: Server,
    selected: bool,
    on_select: EventHandler<()>,
}

impl Component for ServerCard {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let p = self.p;
        let on_select = self.on_select.clone();
        let s = &self.server;
        rect()
            .width(Size::flex(1.))
            .corner_radius(18.)
            .background(if *hover.read() { p.surface_2 } else { p.surface })
            .border(if self.selected {
                Some(Border::new().fill(p.key).width(2.))
            } else {
                None
            })
            .padding(Gaps::new_all(18.))
            .spacing(6.)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| on_select.call(()))
            .child(chip(
                p,
                s.edition.label(),
                s.edition == dl_core::distribution::Edition::Java,
            ))
            .child(
                label()
                    .text(s.name.clone())
                    .font_size(18.)
                    .font_weight(FontWeight::BOLD)
                    .color(p.text),
            )
            .child(label().text(s.address()).font_size(12.5).color(p.muted))
            .children(
                s.description
                    .clone()
                    .map(|d| label().text(d).font_size(12.5).color(p.muted).max_lines(2)),
            )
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
