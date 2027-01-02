//! The launcher's own updates: the version chip in the top bar (a blinking badge and a tooltip
//! when a new version is out) and the update window (check, download and install, settings).

use std::time::Duration;

use dl_core::app_update::{self, Package, Release};
use freya::{animation::*, prelude::*};

use crate::{
    app::{AppState, background, open_link, update_settings},
    boot,
    home::{GlassButton, ProgressBar, ago, now_secs},
    palette::Palette,
    widgets::{PrimaryButton, use_enter},
};

const FIRST_CHECK_SECS: u64 = 30;
const CHECK_EVERY_SECS: u64 = 12 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateUi {
    pub latest: Option<Release>,
    pub checked_at: Option<u64>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub checking: bool,
    /// (done, total) while downloading
    pub progress: Option<(u64, u64)>,
    pub installing: bool,
    pub open: bool,
    /// A token for a private repository is saved (read when the window opens)
    pub token_set: bool,
}

/// Checks in the background: once shortly after start, then every 12 hours (when on in the
/// update window). Between checks a sleeping thread, nothing else.
pub fn start_checks(state: AppState) {
    background(|| std::thread::sleep(Duration::from_secs(FIRST_CHECK_SECS)), move |_| tick(state));
}

fn tick(state: AppState) {
    if state.settings.peek().update_auto_check && app_update::repo().is_some() {
        check_now(state);
    }
    background(|| std::thread::sleep(Duration::from_secs(CHECK_EVERY_SECS)), move |_| tick(state));
}

pub fn check_now(state: AppState) {
    let mut update = state.update;
    if update.peek().checking || update.peek().installing {
        return;
    }
    {
        let mut u = update.write();
        u.checking = true;
        u.error = None;
        u.notice = None;
    }
    let prerelease = state.settings.peek().update_prerelease;
    background(
        move || app_update::check(&dl_core::accounts::os_secrets(&boot().dirs), prerelease),
        move |result| {
            let mut u = update.write();
            u.checking = false;
            u.checked_at = Some(now_secs());
            match result {
                Ok(latest) => {
                    if latest.is_none() && u.open {
                        u.notice = Some("지금 최신 버전이에요.".into());
                    }
                    u.latest = latest;
                }
                Err(e) => u.error = Some(e),
            }
        },
    );
}

fn open_window(state: AppState) {
    let mut update = state.update;
    {
        let mut u = update.write();
        u.open = true;
        u.notice = None;
    }
    background(
        || app_update::token_set(&dl_core::accounts::os_secrets(&boot().dirs)),
        move |set| update.write().token_set = set,
    );
}

fn install(state: AppState) {
    let mut update = state.update;
    let Some(release) = update.peek().latest.clone() else { return };
    if matches!(*state.play.peek(), crate::play::PlayState::Started) {
        update.write().error = Some("게임을 끈 뒤에 업데이트해 주세요.".into());
        return;
    }
    // the launcher quits to update: not in the middle of placing a server's files
    if state.play.peek().busy() {
        update.write().error = Some("서버 준비가 끝난 뒤에 업데이트해 주세요.".into());
        return;
    }
    {
        let mut u = update.write();
        u.installing = true;
        u.error = None;
        u.notice = None;
        u.progress = Some((0, 0));
    }
    let (tx, mut rx) = futures_channel::mpsc::unbounded::<(u64, u64)>();
    spawn(async move {
        use futures_util::StreamExt;
        while let Some(p) = rx.next().await {
            update.write().progress = Some(p);
        }
    });
    background(
        move || {
            let mut last = 0u64;
            app_update::download_and_install(&dl_core::accounts::os_secrets(&boot().dirs), &release, |done, total| {
                // a few hundred updates for a big file, not one per read
                if done == total || done.saturating_sub(last) >= 512 * 1024 {
                    last = done;
                    let _ = tx.unbounded_send((done, total));
                }
            })
        },
        move |result| match result {
            Ok(()) => {
                {
                    let mut u = update.write();
                    u.notice = Some("설치를 시작했어요. 런처가 꺼진 뒤 새 버전으로 다시 켜져요.".into());
                    u.progress = None;
                }
                // a moment to read it, then quit for real (not to the tray): the helper waits for this process
                background(|| std::thread::sleep(Duration::from_millis(900)), |_| std::process::exit(0));
            }
            Err(e) => {
                let mut u = update.write();
                u.installing = false;
                u.progress = None;
                u.error = Some(format!("업데이트하지 못했어요. {e}"));
            }
        },
    );
}

/// `v0.1.1` in the top bar. With a new version: an outline, a blinking dot and a tooltip.
#[derive(PartialEq)]
pub struct VersionChip {
    pub p: Palette,
    pub state: AppState,
}

impl Component for VersionChip {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let mut hover = use_state(|| false);
        let newer = state.update.read().latest.as_ref().map(|r| r.version.clone());
        let reduce_motion = state.settings.read().reduce_motion;
        // the dot breathes only while there is news and someone can see it
        let blink = use_animation(|conf| {
            conf.on_finish(OnFinish::reverse());
            AnimNum::new(1., 0.2).time(650).ease(Ease::InOut)
        });
        let animate = newer.is_some() && !reduce_motion && state.motion_allowed();
        use_side_effect_with_deps(&animate, move |on| {
            let mut blink = blink;
            if *on {
                blink.start();
            } else {
                blink.reset();
            }
        });
        let tip = match &newer {
            Some(v) => format!("새 버전이 나왔어요: v{v} (눌러서 업데이트)"),
            None => "도트 런처 버전 · 눌러서 업데이트 확인".to_owned(),
        };
        let dot_opacity = if animate { blink.get().value() } else { 1. };
        rect()
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(6.)
                    .height(Size::px(30.))
                    .padding(Gaps::new_symmetric(0., 11.))
                    .corner_radius(99.)
                    .background(if *hover.read() { p.glass_strong } else { p.glass })
                    .border(newer.is_some().then(|| Border::new().fill(p.key).width(1.).alignment(BorderAlignment::Inner)))
                    .on_pointer_enter(move |_| hover.set(true))
                    .on_pointer_leave(move |_| hover.set(false))
                    .on_press(move |_| open_window(state))
                    .child(
                        label()
                            .text(format!("v{}", app_update::VERSION))
                            .font_size(12.5)
                            .color(if newer.is_some() || *hover.read() { p.text } else { p.muted }),
                    )
                    .children(newer.is_some().then(|| {
                        rect().width(Size::px(8.)).height(Size::px(8.)).corner_radius(4.).background(p.key).opacity(dot_opacity).into_element()
                    })),
            )
            .children((*hover.read()).then(|| {
                rect()
                    .position(Position::new_absolute().top(38.).right(0.))
                    .layer(30)
                    .padding(Gaps::new_symmetric(6., 10.))
                    .corner_radius(8.)
                    .background(p.surface_2)
                    .child(label().text(tip).font_size(12.5).color(p.text).max_lines(1))
                    .into_element()
            }))
    }
}

/// The update window
#[derive(PartialEq)]
pub struct UpdateModal {
    pub p: Palette,
    pub state: AppState,
}

impl Component for UpdateModal {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let (opacity, offset) = use_enter(state.settings.read().reduce_motion);
        let mut update = state.update;
        let mut token = use_state(String::new);
        let u = update.read().clone();
        let settings = state.settings.read().clone();
        let package = app_update::package();
        let asset = u.latest.as_ref().and_then(app_update::asset_for).cloned();
        let close = move || {
            let mut update = update;
            if !update.peek().installing {
                update.write().open = false;
            }
        };

        let fact = |name: &'static str, value: String| {
            rect()
                .horizontal()
                .spacing(14.)
                .child(label().text(name).width(Size::px(84.)).font_size(13.).color(p.muted))
                .child(label().text(value).font_size(13.).color(p.text).width(Size::flex(1.)))
                .into_element()
        };
        let repo = app_update::repo();
        let facts = rect()
            .width(Size::fill())
            .spacing(4.)
            .content(Content::Flex)
            .child(fact("지금 버전", format!("v{}", app_update::VERSION)))
            .child(fact("받는 곳", repo.clone().unwrap_or_else(|| "이 빌드에는 저장소가 정해져 있지 않아요".into())))
            .child(fact(
                "마지막 확인",
                u.checked_at.map_or_else(|| "아직 확인하지 않았어요".to_owned(), ago),
            ));

        let release = u.latest.as_ref().map(|r| {
            let size = asset.as_ref().map(|a| format!(" · {:.1} MB", a.size as f64 / 1_048_576.)).unwrap_or_default();
            rect()
                .width(Size::fill())
                .spacing(8.)
                .padding(Gaps::new_symmetric(10., 12.))
                .corner_radius(12.)
                .background(p.surface_2)
                .child(
                    rect()
                        .horizontal()
                        .cross_align(Alignment::Center)
                        .spacing(8.)
                        .child(label().text(format!("새 버전 v{}", r.version)).font_weight(FontWeight::BOLD).color(p.text))
                        .children(r.prerelease.then(|| crate::widgets::chip(p, "시험판", false).into_element()))
                        .child(label().text(format!("{}{size}", r.published_at.get(..10).unwrap_or(""))).font_size(12.).color(p.muted)),
                )
                .children((!r.notes.trim().is_empty()).then(|| {
                    ScrollView::new()
                        .width(Size::fill())
                        .max_height(Size::px(170.))
                        .child(label().text(r.notes.trim().to_owned()).font_size(12.5).color(p.muted).width(Size::fill()))
                        .into_element()
                }))
                .into_element()
        });

        let message = |text: &String, color: Color| label().text(text.clone()).font_size(13.).color(color).into_element();
        let fraction = u.progress.and_then(|(d, t)| (t > 0).then(|| d as f32 / t as f32));

        let can_install = package != Package::Manual && asset.is_some();
        let page = u.latest.as_ref().map(|r| r.page_url.clone()).or_else(app_update::releases_page);
        let mut buttons = rect().horizontal().spacing(8.).main_align(Alignment::End).width(Size::fill());
        buttons = buttons.child(GlassButton {
            p,
            text: if u.checking { "확인하는 중…" } else { "지금 확인" },
            on_press: EventHandler::new(move |_| check_now(state)),
        });
        if u.latest.is_some() {
            if can_install {
                buttons = buttons.child(PrimaryButton {
                    p,
                    text: if u.installing { "받는 중…" } else { "받고 설치" },
                    enabled: !u.installing,
                    on_press: EventHandler::new(move |_| install(state)),
                });
            } else if let Some(page) = page.clone() {
                buttons = buttons.child(PrimaryButton {
                    p,
                    text: "릴리스 페이지 열기",
                    enabled: true,
                    on_press: EventHandler::new(move |_| open_link(&page)),
                });
            }
        }
        let hint = u.latest.as_ref().and_then(|_| {
            if package == Package::Manual {
                Some("이 실행 방식(개발용·다른 OS)은 릴리스 페이지에서 직접 받아 바꿔 주세요.")
            } else if asset.is_none() {
                Some("이 릴리스에는 이 설치 방식의 파일이 없어요. 릴리스 페이지에서 받아 주세요.")
            } else {
                None
            }
        });

        let toggle = move |value: bool, apply: fn(&mut dl_core::Settings, bool)| {
            Switch::new(WritableSetter::new(value, move |v: bool| update_settings(state.settings, state.problem, |s| apply(s, v))))
        };
        let row = |title: &'static str, control: Element| {
            rect()
                .width(Size::fill())
                .horizontal()
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .child(label().text(title).font_size(13.).color(p.text).width(Size::flex(1.)))
                .child(control)
                .into_element()
        };
        let mut save_token = move |text: String| {
            let text = text.trim().to_owned();
            background(
                move || app_update::set_token(&dl_core::accounts::os_secrets(&boot().dirs), &text).map(|()| !text.is_empty()),
                move |r| {
                    let mut u = update.write();
                    match r {
                        Ok(set) => {
                            u.token_set = set;
                            u.notice = Some(if set { "토큰을 저장했어요. 다시 확인해 보세요." } else { "토큰을 지웠어요." }.into());
                        }
                        Err(e) => u.error = Some(e),
                    }
                },
            );
            token.set(String::new());
        };
        let token_state = if u.token_set {
            "지금은 여기서 넣은 토큰을 써요."
        } else if app_update::has_build_token() {
            "지금은 빌드에 넣은 토큰을 써요."
        } else {
            "지금은 토큰 없이 공개 저장소로 확인해요."
        };
        let settings_box = rect()
            .width(Size::fill())
            .spacing(10.)
            .padding(Gaps::new(12., 0., 0., 0.))
            .child(row("자동으로 확인 (켜 둔 동안 12시간마다)", toggle(settings.update_auto_check, |s, v| s.update_auto_check = v).into_element()))
            .child(row("시험판(pre-release)도 받기", toggle(settings.update_prerelease, |s, v| s.update_prerelease = v).into_element()))
            .child(label().text("비공개 저장소 토큰").font_size(13.).color(p.text))
            .child(
                label()
                    .text(format!("저장소가 비공개면 그 저장소의 내용을 읽을 수 있는 GitHub 토큰이 필요해요(세분화된 토큰, Contents 읽기만). 토큰은 OS 보호 저장소에만 둬요. {token_state}"))
                    .font_size(12.)
                    .color(p.muted)
                    .width(Size::fill()),
            )
            .child(
                rect()
                    .width(Size::fill())
                    .horizontal()
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .spacing(8.)
                    .child(
                        Input::new(token)
                            .mode(InputMode::new_password())
                            .placeholder("github_pat_…")
                            .width(Size::flex(1.))
                            .on_submit(move |text: String| save_token(text)),
                    )
                    .child(GlassButton { p, text: "저장", on_press: EventHandler::new(move |_| save_token(token.read().clone())) })
                    .children(u.token_set.then(|| {
                        GlassButton { p, text: "지우기", on_press: EventHandler::new(move |_| save_token(String::new())) }.into_element()
                    })),
            );

        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(crate::app::LAYER_DIALOG)
            .background(p.bg.with_a(170))
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .on_press(move |_| close())
            .child(
                rect()
                    .width(Size::px(540.))
                    .max_height(Size::percent(86.))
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
                            .child(label().text("도트 런처 업데이트").font_size(20.).font_weight(FontWeight::BOLD).color(p.text).width(Size::flex(1.)))
                            .child(GlassButton { p, text: "닫기", on_press: EventHandler::new(move |_| close()) }),
                    )
                    .child(
                        ScrollView::new().width(Size::fill()).max_height(Size::px(470.)).child(
                            rect()
                                .width(Size::fill())
                                .spacing(12.)
                                .child(facts)
                                .children(release)
                                .children(u.error.as_ref().map(|e| message(e, p.danger)))
                                .children(u.notice.as_ref().map(|n| message(n, p.online)))
                                .children(u.progress.map(|_| {
                                    rect()
                                        .width(Size::fill())
                                        .spacing(6.)
                                        .child(
                                            label()
                                                .text(match fraction {
                                                    Some(f) => format!("받는 중… {}%", (f * 100.) as u32),
                                                    None => "받는 중…".into(),
                                                })
                                                .font_size(12.5)
                                                .color(p.muted),
                                        )
                                        .child(ProgressBar { p, fraction })
                                        .into_element()
                                }))
                                .child(buttons)
                                .children(hint.map(|h| label().text(h).font_size(12.).color(p.muted).into_element()))
                                .child(settings_box),
                        ),
                    ),
            )
    }
}
