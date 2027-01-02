//! Account and settings pages (the home page lives in `home.rs`).

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use dl_core::{
    Settings, ThemePreference,
    accounts::{self, AccountError, AccountList},
    auth::{self, AuthError, XboxProblem},
    distribution::Origin,
    memory,
};
use freya::prelude::*;

use crate::{
    app::{AppState, background, open_link, update_settings},
    boot,
    palette::Palette,
    widgets::{PrimaryButton, card, chip, page, section_title, setting_row, use_enter},
};

/// What the sign-in is doing
#[derive(Debug, Clone, PartialEq)]
enum SignIn {
    Idle,
    /// Waiting for the player in the browser
    Browser,
    /// Waiting for the code to be entered on another device
    Device { user_code: String, uri: String },
    /// Checking Xbox and Minecraft
    Checking,
    Done(String),
    /// Not an error: Mojang has not approved the app ID yet
    Waiting(String),
    Failed(String),
}

/// Player-facing text for a sign-in problem (guide §6)
fn problem_text(e: &AccountError) -> String {
    match e {
        AccountError::Auth(a) => match a {
            AuthError::NotConfigured => "이 빌드에는 Microsoft 로그인이 설정되지 않았어요. 런처를 배포한 곳에서 받은 공식 빌드를 써 주세요.".into(),
            AuthError::Cancelled => "로그인을 취소했어요.".into(),
            AuthError::TimedOut => "로그인 시간이 지났어요. 다시 시도해 주세요.".into(),
            AuthError::Network(_) => "인터넷 연결을 확인하고 다시 시도해 주세요.".into(),
            AuthError::Rejected(code) if code == "invalid_grant" => "저장된 로그인이 만료됐어요. 다시 로그인해 주세요.".into(),
            AuthError::Rejected(code) => format!("Microsoft가 로그인을 거절했어요 ({code})."),
            AuthError::NotApproved => "이 런처는 아직 Minecraft 로그인 승인을 기다리고 있어요. 승인되면 바로 쓸 수 있어요.".into(),
            AuthError::Xbox(x) => match x {
                XboxProblem::NoXboxAccount => "이 계정에는 Xbox 프로필이 없어요. xbox.com에서 프로필을 먼저 만들어 주세요.".into(),
                XboxProblem::CountryNotAllowed => "이 계정의 국가에서는 Xbox Live를 쓸 수 없어요.".into(),
                XboxProblem::AdultVerificationNeeded => "한국 계정은 Xbox 페이지에서 성인 인증을 마쳐야 할 수 있어요. xbox.com에 로그인해 안내를 따라 주세요.".into(),
                XboxProblem::ChildAccount => "자녀 계정은 보호자가 가족 그룹에 추가해야 해요.".into(),
                XboxProblem::Banned => "이 계정은 Xbox Live 이용이 제한돼 있어요.".into(),
                XboxProblem::Other(code) => format!("Xbox Live가 로그인을 거절했어요 (코드 {code})."),
            },
            AuthError::NoGame => "이 계정에는 Minecraft: Java Edition이 없어요.".into(),
            AuthError::NoProfile => "Minecraft 프로필(플레이어 이름)이 아직 없어요. 공식 런처나 minecraft.net에서 이름을 먼저 정해 주세요.".into(),
            AuthError::Unexpected(what) => format!("{what}에서 예상하지 못한 응답이 왔어요. 잠시 뒤 다시 시도해 주세요."),
        },
        AccountError::Secrets(_) => "이 PC의 자격 증명 저장소를 쓸 수 없어 로그인을 저장하지 못했어요.".into(),
        AccountError::File(_) => "계정 목록 파일을 저장하지 못했어요.".into(),
        AccountError::SignedOut => "저장된 로그인이 없어요. 다시 로그인해 주세요.".into(),
    }
}

#[derive(PartialEq)]
pub struct Account {
    pub p: Palette,
    pub reduce_motion: bool,
    pub state: AppState,
}

impl Component for Account {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let enter = use_enter(self.reduce_motion);
        let mut sign_in = use_state(|| SignIn::Idle);
        let cancel = use_state(|| Arc::new(AtomicBool::new(false)));
        let mut accounts = self.state.accounts;
        let state = self.state;
        let busy = matches!(*sign_in.read(), SignIn::Browser | SignIn::Device { .. } | SignIn::Checking);

        let finish = move |result: Result<accounts::AccountList, AccountError>| match result {
            Ok(list) => {
                let name = list.active_account().map(|a| a.name.clone()).unwrap_or_default();
                accounts.set(list);
                crate::skin_page::load_skins(state);
                sign_in.set(SignIn::Done(name));
            }
            Err(e @ AccountError::Auth(AuthError::NotApproved)) => sign_in.set(SignIn::Waiting(problem_text(&e))),
            Err(e) => sign_in.set(SignIn::Failed(problem_text(&e))),
        };

        let start_browser = move |_| {
            let Some(client_id) = auth::client_id() else {
                sign_in.set(SignIn::Failed(problem_text(&AuthError::NotConfigured.into())));
                return;
            };
            let flag = Arc::new(AtomicBool::new(false));
            let mut cancel = cancel;
            cancel.set(flag.clone());
            match auth::BrowserLogin::start(client_id) {
                Ok(login) => {
                    open_link(&login.url);
                    sign_in.set(SignIn::Browser);
                    background(
                        move || {
                            let tokens = login.finish(client_id, &flag)?;
                            let store = accounts::os_store(&boot().dirs);
                            store.finish_sign_in(&tokens)?;
                            Ok(store.load())
                        },
                        finish,
                    );
                }
                Err(e) => sign_in.set(SignIn::Failed(problem_text(&e.into()))),
            }
        };

        let mut start_device = move |_| {
            let Some(client_id) = auth::client_id() else {
                sign_in.set(SignIn::Failed(problem_text(&AuthError::NotConfigured.into())));
                return;
            };
            let flag = Arc::new(AtomicBool::new(false));
            let mut cancel = cancel;
            cancel.set(flag.clone());
            sign_in.set(SignIn::Checking);
            background(
                move || auth::device_code_start(client_id),
                move |result| match result {
                    Ok(code) => {
                        sign_in.set(SignIn::Device { user_code: code.user_code.clone(), uri: code.verification_uri.clone() });
                        background(
                            move || {
                                let tokens = auth::device_code_finish(client_id, &code, &flag)?;
                                let store = accounts::os_store(&boot().dirs);
                                store.finish_sign_in(&tokens)?;
                                Ok(store.load())
                            },
                            finish,
                        );
                    }
                    Err(e) => sign_in.set(SignIn::Failed(problem_text(&e.into()))),
                },
            );
        };

        let status: Option<Element> = match &*sign_in.read() {
            SignIn::Idle => None,
            SignIn::Browser => Some(
                rect()
                    .spacing(8.)
                    .child(label().text("브라우저에서 로그인을 마쳐 주세요. 끝나면 자동으로 이어져요.").color(p.text))
                    .child(cancel_button(p, cancel.read().clone()))
                    .into_element(),
            ),
            SignIn::Device { user_code, uri } => Some(
                rect()
                    .spacing(8.)
                    .child(label().text(format!("다른 기기에서 {uri} 에 접속해 아래 코드를 입력하세요.")).color(p.text))
                    .child(label().text(user_code.clone()).font_size(28.).font_weight(FontWeight::BOLD).color(p.text))
                    .child(cancel_button(p, cancel.read().clone()))
                    .into_element(),
            ),
            SignIn::Checking => Some(label().text("확인하는 중…").color(p.muted).into_element()),
            SignIn::Done(name) => Some(label().text(format!("{name} 계정으로 로그인했어요.")).color(p.key_text).into_element()),
            SignIn::Waiting(text) => Some(label().text(text.clone()).color(p.key_text).into_element()),
            SignIn::Failed(text) => Some(label().text(text.clone()).color(p.danger).into_element()),
        };

        let list: AccountList = accounts.read().clone();
        let active = list.active.clone();
        let rows = list.accounts.into_iter().map(move |a| {
            let uuid = a.uuid.clone();
            let is_active = active.as_deref() == Some(a.uuid.as_str());
            let switch = {
                let uuid = uuid.clone();
                move |_| {
                    if let Ok(list) = accounts::os_store(&boot().dirs).set_active(&uuid) {
                        accounts.set(list);
                    }
                }
            };
            let sign_out = move |_| match accounts::os_store(&boot().dirs).remove(&uuid) {
                Ok(list) => {
                    dl_core::skins::forget(&boot().dirs, &uuid);
                    let mut skins = state.skins;
                    let mut map = skins.peek().clone();
                    map.remove(&uuid);
                    skins.set(map);
                    accounts.set(list);
                }
                Err(e) => sign_in.set(SignIn::Failed(problem_text(&e))),
            };
            rect()
                .width(Size::fill())
                .horizontal()
                .content(Content::Flex)
                .cross_align(Alignment::Center)
                .spacing(12.)
                .child(crate::skin::face(p, state.skins.read().get(&a.uuid).cloned(), 32.))
                .child(label().text(a.name.clone()).font_weight(FontWeight::SEMI_BOLD).color(p.text).width(Size::flex(1.)))
                .child(if is_active {
                    chip(p, "사용 중", true).into_element()
                } else {
                    small_button(p, "이 계정 사용", EventHandler::new(switch)).into_element()
                })
                .child(small_button(p, "로그아웃", EventHandler::new(sign_out)))
                .into_element()
        });

        let configured = auth::client_id().is_some();
        page(
            p,
            enter,
            "계정",
            None,
            rect()
                .width(Size::fill())
                .spacing(16.)
                .child(
                    card(p)
                        .child(
                            rect()
                                .horizontal()
                                .spacing(10.)
                                .child(PrimaryButton {
                                    p,
                                    text: "Microsoft로 로그인",
                                    enabled: configured && !busy,
                                    on_press: EventHandler::new(start_browser),
                                })
                                .child(small_button(p, "다른 기기에서 코드로 로그인", EventHandler::new(move |e| {
                                    if !busy {
                                        start_device(e)
                                    }
                                }))),
                        )
                        .children(status)
                        .child(
                            label()
                                .text(if configured {
                                    "비밀번호는 런처가 보지 않아요. 로그인 정보는 이 PC에만 저장돼요."
                                } else {
                                    "이 빌드에는 Microsoft 로그인이 설정되지 않았어요 (DL_MS_CLIENT_ID)."
                                })
                                .font_size(12.5)
                                .color(p.muted),
                        ),
                )
                .child(section_title(p, "로그인한 계정"))
                .child(card(p).children(rows).child(if list_is_empty(&self.state) {
                    label().text("아직 로그인한 계정이 없어요.").color(p.muted).into_element()
                } else {
                    rect().into_element()
                })),
        )
    }
}

fn list_is_empty(state: &AppState) -> bool {
    state.accounts.read().accounts.is_empty()
}

fn cancel_button(p: Palette, flag: Arc<AtomicBool>) -> impl IntoElement {
    small_button(p, "취소", EventHandler::new(move |_| flag.store(true, Ordering::Relaxed)))
}

/// A quiet button with text
pub(crate) fn small_button(p: Palette, text: &'static str, on_press: EventHandler<()>) -> impl IntoElement {
    rect()
        .padding(Gaps::new_symmetric(8., 14.))
        .corner_radius(10.)
        .background(p.surface_2)
        .on_press(move |_| on_press.call(()))
        .child(label().text(text).font_size(13.).color(p.text))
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
                    Origin::Player => "직접 입력",
                };
                format!("{} ({by})", source.location)
            }
            Ok(None) => match &current.distribution {
                Some(typed) => format!("{typed} (직접 입력)"),
                None => "설정되지 않음".into(),
            },
            Err(e) => format!("사용할 수 없음: {e}"),
        };
        let fixed = matches!(&boot().source, Ok(Some(_)));
        let dirs = &boot().dirs;
        // what the chosen server gets and asks for
        let chosen_memory = current.chosen_memory();
        let chosen_server = self.state.chosen();
        let wanted = chosen_server.as_ref().and_then(|s| self.state.wanted_memory.read().get(&s.id).copied());
        let given = memory::text(memory::for_game(chosen_memory, wanted, memory::pc_gb()));
        let pc = memory::pc_gb().map(|gb| format!(" · 이 PC {gb}GB")).unwrap_or_default();
        let memory_note = match (&chosen_server, wanted) {
            (Some(server), Some(wanted)) => format!("{}에 {given} ({}{pc})", server.name, crate::memory_view::wanted_text(wanted)),
            _ if chosen_memory.is_none() => format!("서버가 정한 만큼, 정하지 않은 서버는 {given}{pc}"),
            _ => format!("모드가 많으면 늘려요{pc}"),
        };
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
                .child(section_title(p, "서버 목록"))
                .child(if fixed {
                    card(p)
                        .spacing(4.)
                        .child(label().text("관리자가 정해 둔 주소").font_weight(FontWeight::SEMI_BOLD).color(p.text))
                        .child(label().text(source.clone()).font_size(12.5).color(p.muted))
                        .into_element()
                } else {
                    crate::widgets::DistributionField { p, state: self.state }.into_element()
                })
                .child(section_title(p, "화면"))
                .child(setting_row(
                    p,
                    "테마",
                    "",
                    SegmentedButton::new()
                        .child(theme_button(ThemePreference::System, "시스템"))
                        .child(theme_button(ThemePreference::Light, "라이트"))
                        .child(theme_button(ThemePreference::Dark, "다크")),
                ))
                .child(setting_row(
                    p,
                    "애니메이션 줄이기",
                    "",
                    toggle(current.reduce_motion, |s, v| s.reduce_motion = v),
                ))
                .child(setting_row(
                    p,
                    "움직이는 배경",
                    "홈 배경이 커서를 따라 움직여요",
                    toggle(current.parallax_background, |s, v| s.parallax_background = v),
                ))
                .child(section_title(p, "게임"))
                .child(setting_row(
                    p,
                    "게임 메모리",
                    memory_note,
                    SegmentedButton::new()
                        .child(
                            ButtonSegment::new()
                                .selected(chosen_memory.is_none())
                                .on_press(move |_| update_settings(settings, problem, |s| s.game_memory_auto = true))
                                .child("자동"),
                        )
                        .children(memory::choices(memory::pc_gb(), chosen_memory).into_iter().map(move |mb| {
                            ButtonSegment::new()
                                .selected(chosen_memory == Some(mb))
                                .on_press(move |_| {
                                    update_settings(settings, problem, |s| {
                                        s.game_memory_auto = false;
                                        s.game_memory_mb = mb;
                                    })
                                })
                                .child(memory::text(mb))
                                .into_element()
                        })),
                ))
                .child(setting_row(
                    p,
                    "게임 중 런처 숨기기",
                    "게임 창이 뜨면 최소화하고, 게임이 끝나면 다시 보여 줍니다",
                    toggle(current.hide_while_playing, |s, v| s.hide_while_playing = v),
                ))
                .child(section_title(p, "정보"))
                .child(
                    card(p)
                        .spacing(8.)
                        .child(info_line(p, "버전", format!("{} · 화면 {:.0}%", env!("CARGO_PKG_VERSION"), scale * 100.)))
                        .child(info_line(p, "데이터 폴더", dirs.root().display().to_string())),
                )
                .child(
                    rect()
                        .width(Size::fill())
                        .spacing(3.)
                        .padding(Gaps::new(6., 4., 0., 4.))
                        // GPL-3.0 Appropriate Legal Notices + section 7(b) attribution (NOTICE)
                        .child(label().text(dl_core::brand::ATTRIBUTION).font_size(12.).color(p.muted))
                        .child(
                            label()
                                .text(
                                    "Copyright (C) 2026 Doteuu · GNU GPL v3.0 (추가 조항 포함), 보증 없음 · \
                                     github.com/Doteuu-Graphics/Doteuu_Launcher",
                                )
                                .font_size(12.)
                                .color(p.muted),
                        )
                        // Minecraft 이용 가이드라인: 공식 제품이나 Mojang·Microsoft와 관련된 것처럼 보이지 않게 한다
                        .child(
                            label()
                                .text("NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.")
                                .font_size(12.)
                                .color(p.muted),
                        ),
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
