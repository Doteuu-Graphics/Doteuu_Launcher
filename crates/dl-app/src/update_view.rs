//! The launcher's own updates: the version chip in the top bar (a blinking badge and a tooltip
//! when a new version is out) and the update window (check, download and install, settings).
//! The launcher looks for a new version when it starts and when Play is pressed, and asks to
//! update first; a check that fails never keeps anyone from playing.

use std::time::Duration;

use dl_core::{
    app_update::{self, Package, Release},
    distribution::Server,
};
use freya::{animation::*, prelude::*};

use crate::{
    app::{AppState, background, open_link, update_settings},
    boot,
    home::{GlassButton, ProgressBar, ago, now_secs},
    palette::Palette,
    play::{BedrockVersions, PlayState},
    widgets::{PrimaryButton, use_enter},
};

/// Play goes by a check this recent instead of asking GitHub again
const FRESH_SECS: u64 = 5 * 60;
const CHECK_EVERY_SECS: u64 = 12 * 60 * 60;
/// Room for the version chip's tooltip, and about how wide the chip is
const TIP_WIDTH: f32 = 380.;
const TIP_RIGHT: f32 = 66.;

/// What the player is about to start
#[derive(Debug, Clone, PartialEq)]
pub enum Game {
    Java(Box<Server>),
    Bedrock { name: String, host: String, port: u16, versions: BedrockVersions },
}

/// Why the update window opened by itself
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// The launcher was just started
    Start,
    /// Play was pressed: this game waits for the answer
    Play(Game),
}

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
    /// Set when the launcher asks to update, not when the player opened the window
    pub ask: Option<Ask>,
    /// The version the player chose to play without, until the launcher closes
    pub skipped: Option<String>,
    /// A token for a private repository is saved (read when the window opens)
    pub token_set: bool,
}

impl UpdateUi {
    /// The last check worked and is recent enough to go by
    fn fresh(&self, now: u64) -> bool {
        self.error.is_none() && self.checked_at.is_some_and(|at| now.saturating_sub(at) < FRESH_SECS)
    }

    /// A newer launcher is out and the player has not chosen to play without it
    fn should_ask(&self) -> bool {
        self.latest.as_ref().is_some_and(|r| self.skipped.as_ref() != Some(&r.version))
    }
}

/// Checks by itself: on in the update window, and a build that knows its repository
fn automatic(state: AppState) -> bool {
    state.settings.peek().update_auto_check && app_update::repo().is_some()
}

/// Checks in the background: right at the start, then every 12 hours (when on in the update
/// window). Between checks a sleeping thread, nothing else.
pub fn start_checks(state: AppState) {
    if automatic(state) {
        check(state, move || {
            // Play was pressed meanwhile: it asks for itself
            let idle = matches!(*state.play.peek(), PlayState::Idle);
            if idle && !state.update.peek().open && state.update.peek().should_ask() {
                ask(state, Ask::Start);
            }
        });
    }
    later(state);
}

fn later(state: AppState) {
    background(
        || std::thread::sleep(Duration::from_secs(CHECK_EVERY_SECS)),
        move |_| {
            if automatic(state) {
                check_now(state);
            }
            later(state);
        },
    );
}

fn ask(state: AppState, why: Ask) {
    let mut update = state.update;
    let mut u = update.write();
    u.ask = Some(why);
    u.open = true;
    u.error = None;
    u.notice = None;
}

/// Play comes through here. The game starts at once when this is the newest launcher, when that
/// could not be found out, or when the player already chose to go on with this version.
pub fn play(state: AppState, game: Game) {
    let mut playing = state.play;
    if playing.peek().busy() {
        return;
    }
    // with a game open the launcher could not be replaced anyway
    if !automatic(state) || *playing.peek() == PlayState::Started {
        return start_game(state, game);
    }
    if state.update.peek().fresh(now_secs()) {
        return ask_or_start(state, game);
    }
    playing.set(PlayState::CheckingLauncher);
    let cancel = state.play_cancel.peek().clone();
    check(state, move || {
        if cancel.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return playing.set(PlayState::Idle);
        }
        ask_or_start(state, game)
    });
}

fn ask_or_start(state: AppState, game: Game) {
    if state.update.peek().should_ask() {
        let mut playing = state.play;
        playing.set(PlayState::Idle);
        ask(state, Ask::Play(game));
    } else {
        start_game(state, game);
    }
}

fn start_game(state: AppState, game: Game) {
    let mut playing = state.play;
    if playing.peek().busy() {
        playing.set(PlayState::Idle);
    }
    match game {
        Game::Java(server) => crate::play::start(state, *server, state.play_cancel.peek().clone()),
        Game::Bedrock { name, host, port, versions } => crate::play::start_bedrock(state, name, host, port, versions),
    }
}

/// "지금 확인" and the check every 12 hours
pub fn check_now(state: AppState) {
    if !state.update.peek().checking && !state.update.peek().installing {
        check(state, || {});
    }
}

/// Asks GitHub and keeps the answer in `state.update`; `then` runs after it, also when it failed.
fn check(state: AppState, then: impl FnOnce() + 'static) {
    let mut update = state.update;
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
            {
                let mut u = update.write();
                u.checking = false;
                u.checked_at = Some(now_secs());
                match result {
                    Ok(latest) => {
                        if latest.is_none() && u.open {
                            u.notice = Some("지금 최신 버전입니다.".into());
                        }
                        u.latest = latest;
                    }
                    Err(e) => u.error = Some(e),
                }
            }
            then();
        },
    );
}

fn open_window(state: AppState) {
    let mut update = state.update;
    {
        let mut u = update.write();
        u.open = true;
        u.ask = None;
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
    if matches!(*state.play.peek(), PlayState::Started) {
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
                    u.notice = Some("설치를 시작했습니다. 런처가 꺼진 뒤 새 버전으로 다시 켜집니다.".into());
                    u.progress = None;
                }
                // a moment to read it, then quit for real (not to the tray): the helper waits for this process
                background(|| std::thread::sleep(Duration::from_millis(900)), |_| std::process::exit(0));
            }
            Err(e) => {
                let mut u = update.write();
                u.installing = false;
                u.progress = None;
                u.error = Some(format!("업데이트하지 못했습니다. {e}"));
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
        let failed = state.update.read().error.is_some();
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
            Some(v) => format!("새 버전이 나왔습니다: v{v} (눌러서 업데이트)"),
            None if failed => "업데이트를 확인하지 못했습니다 · 눌러서 자세히 보기".to_owned(),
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
                // ends where the chip ends: `right` would start the bubble there and leave the window
                rect()
                    .position(Position::new_absolute().top(38.).left(TIP_RIGHT - TIP_WIDTH))
                    .width(Size::px(TIP_WIDTH))
                    .cross_align(Alignment::End)
                    .layer(30)
                    .interactive(false)
                    .child(
                        rect()
                            .padding(Gaps::new_symmetric(6., 10.))
                            .corner_radius(8.)
                            .background(p.surface_2)
                            .child(label().text(tip).font_size(12.5).color(p.text).max_lines(1)),
                    )
                    .into_element()
            }))
    }
}

/// As tall as what is in it; above `height` it scrolls
fn up_to(height: f32, content: impl IntoElement) -> ScrollView {
    ScrollView::new().width(Size::fill()).height(Size::auto()).max_height(Size::px(height)).child(content)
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
                let mut u = update.write();
                u.open = false;
                u.ask = None;
            }
        };
        let asked = u.ask.is_some();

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
            .children((!asked).then(|| fact("받는 곳", repo.clone().unwrap_or_else(|| "이 빌드에는 저장소가 정해져 있지 않습니다".into()))))
            .children((!asked).then(|| {
                fact("마지막 확인", u.checked_at.map_or_else(|| "아직 확인하지 않았습니다".to_owned(), ago))
            }));
        let lead = u.ask.as_ref().map(|ask| match ask {
            Ask::Start => "런처의 새 버전이 나왔습니다. 예전 런처로는 서버 파일을 맞추거나 접속할 때 문제가 생길 수 있으니 먼저 업데이트해 주세요.",
            Ask::Play(_) => "플레이하기 전에 런처를 업데이트해 주세요. 예전 런처로는 서버 파일을 맞추거나 접속할 때 문제가 생길 수 있습니다. 업데이트가 끝나면 런처가 다시 켜지니 플레이를 한 번 더 눌러 주세요.",
        });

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
                    up_to(170., crate::notice_view::release_notes(p, &app_update::notes(r))).into_element()
                }))
                .into_element()
        });

        let message = |text: &String, color: Color| label().text(text.clone()).font_size(13.).color(color).into_element();
        let fraction = u.progress.and_then(|(d, t)| (t > 0).then(|| d as f32 / t as f32));

        let can_install = package != Package::Manual && asset.is_some();
        let page = u.latest.as_ref().map(|r| r.page_url.clone()).or_else(app_update::releases_page);
        let mut buttons = rect().horizontal().spacing(8.).main_align(Alignment::End).width(Size::fill());
        buttons = match (&u.ask, &u.latest) {
            // not while the new version is on its way: the launcher is about to close
            (Some(Ask::Play(game)), Some(latest)) if !u.installing => {
                let (game, version) = (game.clone(), latest.version.clone());
                buttons.child(GlassButton {
                    p,
                    text: "이번에는 그대로 플레이",
                    on_press: EventHandler::new(move |_| {
                        update.write().skipped = Some(version.clone());
                        close();
                        start_game(state, game.clone());
                    }),
                })
            }
            (Some(_), _) => buttons,
            (None, _) => buttons.child(GlassButton {
                p,
                text: if u.checking { "확인하는 중…" } else { "지금 확인" },
                on_press: EventHandler::new(move |_| check_now(state)),
            }),
        };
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
                Some("이 릴리스에는 이 설치 방식의 파일이 없습니다. 릴리스 페이지에서 받아 주세요.")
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
                            u.notice = Some(if set { "토큰을 저장했습니다. 다시 확인해 보세요." } else { "토큰을 지웠습니다." }.into());
                        }
                        Err(e) => u.error = Some(e),
                    }
                },
            );
            token.set(String::new());
        };
        let token_state = if u.token_set {
            "지금은 여기서 넣은 토큰을 씁니다."
        } else if app_update::has_build_token() {
            "지금은 빌드에 넣은 토큰을 씁니다."
        } else {
            "지금은 토큰 없이 공개 저장소로 확인합니다."
        };
        let settings_box = rect()
            .width(Size::fill())
            .spacing(10.)
            .padding(Gaps::new(12., 0., 0., 0.))
            .child(row("자동으로 확인 (켤 때, 플레이할 때, 켜 둔 동안 12시간마다)", toggle(settings.update_auto_check, |s, v| s.update_auto_check = v).into_element()))
            .child(row("시험판(pre-release)도 받기", toggle(settings.update_prerelease, |s, v| s.update_prerelease = v).into_element()))
            .child(label().text("비공개 저장소 토큰").font_size(13.).color(p.text))
            .child(
                label()
                    .text(format!("저장소가 비공개면 그 저장소의 내용을 읽을 수 있는 GitHub 토큰이 필요합니다(세분화된 토큰, Contents 읽기만). 토큰은 OS 보호 저장소에만 둡니다. {token_state}"))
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
                            .child(label().text(if asked { "새 버전으로 업데이트해 주세요" } else { "도트 런처 업데이트" }).font_size(20.).font_weight(FontWeight::BOLD).color(p.text).width(Size::flex(1.)))
                            .child(GlassButton {
                                p,
                                text: if u.ask == Some(Ask::Start) { "나중에" } else { "닫기" },
                                on_press: EventHandler::new(move |_| close()),
                            }),
                    )
                    .child(
                        up_to(
                            470.,
                            rect()
                                .width(Size::fill())
                                .spacing(12.)
                                .children(lead.map(|text| label().text(text).font_size(14.).color(p.text).width(Size::fill()).into_element()))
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
                                .children((!asked).then(|| settings_box.into_element())),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(version: &str) -> UpdateUi {
        let latest = Release {
            tag: format!("v{version}"),
            version: version.into(),
            name: String::new(),
            notes: String::new(),
            published_at: String::new(),
            prerelease: false,
            page_url: String::new(),
            assets: vec![],
        };
        UpdateUi { latest: Some(latest), checked_at: Some(1_000), ..Default::default() }
    }

    #[test]
    fn play_asks_about_a_newer_launcher_until_the_player_goes_on_without_it() {
        assert!(!UpdateUi::default().should_ask());
        let mut u = found("9.0.0");
        assert!(u.should_ask());
        u.skipped = Some("9.0.0".into());
        assert!(!u.should_ask());
        // one more version came out meanwhile
        assert!(UpdateUi { skipped: u.skipped, ..found("9.0.1") }.should_ask());
        // the last check failed, but the version is known from before
        assert!(UpdateUi { error: Some("no internet".into()), ..found("9.0.0") }.should_ask());
    }

    #[test]
    fn a_long_text_scrolls_and_a_short_one_takes_only_its_own_height() {
        use freya_testing::prelude::*;
        fn lines(n: usize) -> impl IntoElement {
            let rows = (0..n).map(|i| rect().width(Size::fill()).height(Size::px(20.)).child(label().text(format!("line {i}"))).into_element());
            rect()
                .width(Size::fill())
                .height(Size::fill())
                .child(up_to(100., rect().width(Size::fill()).children(rows)))
                .child(label().text("below"))
        }
        let y = |test: &freya_testing::TestingRunner, text: &str| {
            test.find(|node, element| Label::try_downcast(element).is_some_and(|l| l.text == text).then(|| node.layout().area.min_y())).unwrap()
        };
        let mut short = launch_test(|| lines(2));
        short.sync_and_update();
        short.sync_and_update();
        assert_eq!(y(&short, "below"), 40.);
        let mut long = launch_test(|| lines(20));
        long.sync_and_update();
        long.sync_and_update();
        assert_eq!(y(&long, "below"), 100.);
        long.scroll((50., 50.), (0., -60.));
        assert!(y(&long, "line 0") < 0., "it did not scroll");
        // and not past the end: 20 lines of 20 in a window of 100
        for _ in 0..20 {
            long.scroll((50., 50.), (0., -60.));
        }
        assert_eq!(y(&long, "line 19"), 80.);
    }

    #[test]
    fn play_goes_by_a_recent_check_that_worked() {
        let u = found("9.0.0");
        assert!(u.fresh(1_000) && u.fresh(1_000 + FRESH_SECS - 1));
        assert!(!u.fresh(1_000 + FRESH_SECS));
        assert!(!UpdateUi { error: Some("no internet".into()), ..u }.fresh(1_000));
        assert!(!UpdateUi::default().fresh(1_000));
    }
}
