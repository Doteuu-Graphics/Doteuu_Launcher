//! Account and settings pages (the home page lives in `home.rs`).

use dl_core::{Settings, ThemePreference, distribution::Origin};
use freya::prelude::*;

use crate::{
    app::{AppState, update_settings},
    boot,
    palette::Palette,
    widgets::{card, chip, page, section_title, setting_row, use_enter},
};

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
    pub state: AppState,
}

impl Component for SettingsPage {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let settings = self.state.settings;
        let problem = self.state.problem;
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
                        .child(info_line(p, "화면 배율", format!("{:.0}%", scale * 100.)))
                        // Minecraft 이용 가이드라인: 공식 제품이나 Mojang·Microsoft와 관련된 것처럼 보이지 않게 한다
                        .child(info_line(
                            p,
                            "안내",
                            "Minecraft 공식 제품이 아니며, Mojang·Microsoft가 승인하거나 관련된 제품이 아닙니다. \
                             (NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.)"
                                .to_owned(),
                        )),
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
