//! Screens. Most are placeholders until their milestone (L2–L4).

use dl_core::{Settings, ThemePreference};
use freya::prelude::*;

use crate::{
    app::{AppPage, update_settings},
    boot,
    palette::Palette,
    widgets::{PrimaryButton, card, chip, page, section_title, setting_row, use_enter},
};

#[derive(PartialEq)]
pub struct Home {
    pub p: Palette,
    pub reduce_motion: bool,
}

impl Component for Home {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let enter = use_enter(self.reduce_motion);
        let mut address = use_state(String::new);
        let mut added = use_state(Vec::<String>::new);
        let mut error = use_state(|| None::<&'static str>);

        let mut submit = move || {
            let value = address.peek().trim().to_owned();
            if value.is_empty() {
                return;
            }
            // Manifest rule (Core MANIFEST_V1 §2.8): absolute addresses must be https.
            if !value.starts_with("https://") {
                error.set(Some("배포 주소는 https:// 로 시작해야 해요."));
                return;
            }
            error.set(None);
            if !added.peek().contains(&value) {
                added.write().push(value);
            }
            address.set(String::new());
        };

        let list = added.read().clone();
        page(
            p,
            enter,
            "어서 오세요",
            Some("서버 관리자가 알려 준 배포 주소를 넣으면, 그 서버에 맞춰 게임을 준비하고 바로 접속하게 해 드려요."),
            rect()
                .width(Size::fill())
                .spacing(14.)
                .child(
                    card(p)
                        .child(
                            label()
                                .text("배포 주소 추가")
                                .font_weight(FontWeight::SEMI_BOLD)
                                .color(p.text),
                        )
                        .child(
                            rect()
                                .width(Size::fill())
                                .horizontal()
                                .content(Content::Flex)
                                .cross_align(Alignment::Center)
                                .spacing(10.)
                                .child(
                                    Input::new(address)
                                        .placeholder(
                                            "https://example.com/distribution.json  (한글 입력도 시험해 보세요)",
                                        )
                                        .width(Size::flex(1.))
                                        .on_submit(move |_| submit()),
                                )
                                .child(PrimaryButton {
                                    p,
                                    text: "추가",
                                    enabled: !address.read().trim().is_empty(),
                                    on_press: EventHandler::new(move |_| submit()),
                                }),
                        )
                        .children((*error.read()).map(|e| label().text(e).font_size(12.5).color(p.danger))),
                )
                .children(list.into_iter().map(move |url| {
                    card(p)
                        .horizontal()
                        .content(Content::Flex)
                        .cross_align(Alignment::Center)
                        .child(
                            rect()
                                .width(Size::flex(1.))
                                .spacing(4.)
                                .child(label().text(url).color(p.text).max_lines(1))
                                .child(
                                    label()
                                        .text("서버 목록 불러오기는 L3에서 만들어요. 지금은 이 화면에만 기억해요.")
                                        .font_size(12.5)
                                        .color(p.muted),
                                ),
                        )
                        .child(chip(p, "대기", false))
                })),
        )
    }
}

#[derive(PartialEq)]
pub struct Placeholder {
    pub p: Palette,
    pub reduce_motion: bool,
    pub page: AppPage,
}

impl Component for Placeholder {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let enter = use_enter(self.reduce_motion);
        let (title, body, stage) = match self.page {
            AppPage::Servers => (
                "서버",
                "구독한 배포의 서버를 카드로 보여 주고, 고르면 바로 플레이해요.",
                "L3",
            ),
            AppPage::Instances => (
                "인스턴스",
                "서버와 상관없이 쓰는 내 게임 사본(바닐라·모드 로더)을 관리해요.",
                "L2",
            ),
            AppPage::Content => (
                "콘텐츠",
                "인스턴스의 모드·리소스팩·쉐이더를 보고 켜고 끄고, Modrinth에서 찾아요.",
                "L4",
            ),
            AppPage::Account => (
                "계정",
                "Microsoft 계정으로 로그인해요. Microsoft Entra 앱 등록이 먼저 필요해요.",
                "L1 후반",
            ),
            _ => ("", "", ""),
        };
        page(
            p,
            enter,
            title,
            Some(body),
            card(p).child(chip(p, format!("{stage}에서 만들어요"), true)),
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
        .horizontal()
        .spacing(12.)
        .child(label().text(name).color(p.muted).width(Size::px(90.)))
        .child(label().text(value).color(p.text))
}
