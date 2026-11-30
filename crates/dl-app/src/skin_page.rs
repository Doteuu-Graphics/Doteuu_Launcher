//! The "스킨" page: the signed-in player's skin in 3D, and changing it (a PNG file, the arm model,
//! back to the default). Nothing changes on the account until the player presses "계정에 적용".

use std::path::{Path, PathBuf};

use dl_core::{
    accounts::{self, AccountError},
    auth,
    skins::{self, SkinError},
};
use freya::prelude::*;

use crate::{
    app::{AppState, Page, background, open_file},
    boot,
    pages::small_button,
    palette::Palette,
    skin::{SkinPixels, SkinViewer, face},
    widgets::{PrimaryButton, card, chip, page, section_title, use_enter},
};

/// Shows the skins saved last time, then asks Minecraft once for the current ones (no polling).
pub fn load_skins(state: AppState) {
    let uuids: Vec<String> = state.accounts.read().accounts.iter().map(|a| a.uuid.clone()).collect();
    if uuids.is_empty() {
        return;
    }
    let mut skins = state.skins;
    let saved = uuids.clone();
    background(
        move || {
            saved
                .iter()
                .filter_map(|u| {
                    let s = skins::cached(&boot().dirs, u)?;
                    Some((u.clone(), SkinPixels::decode(&s.png, s.info.slim)?))
                })
                .collect::<Vec<_>>()
        },
        move |found| {
            let mut map = skins.peek().clone();
            for (uuid, pixels) in found {
                map.entry(uuid).or_insert(pixels);
            }
            skins.set(map);
        },
    );
    background(
        move || uuids.iter().map(|u| (u.clone(), skins::refresh(&boot().dirs, u))).collect::<Vec<_>>(),
        move |results| {
            let mut map = skins.peek().clone();
            for (uuid, result) in results {
                match result {
                    Ok(Some(s)) => {
                        if let Some(pixels) = SkinPixels::decode(&s.png, s.info.slim) {
                            map.insert(uuid, pixels);
                        }
                    }
                    Ok(None) => {
                        map.remove(&uuid);
                    }
                    // offline: keep what was saved
                    Err(_) => {}
                }
            }
            skins.set(map);
        },
    );
}

/// The file the "이미지 편집기로 열기" button hands to the system's image editor
fn editing_file(uuid: &str) -> PathBuf {
    boot().dirs.root().join("skins").join(format!("editing-{uuid}.png"))
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Idle,
    Busy(&'static str),
    Done(String),
    Failed(String),
}

fn skin_problem(e: &SkinError) -> String {
    match e {
        SkinError::Network(_) => "인터넷 연결을 확인하고 다시 시도해 주세요.".into(),
        SkinError::TooMany => "잠시 뒤에 다시 시도해 주세요. 짧은 시간에 너무 여러 번 바꿨어요.".into(),
        SkinError::NotASkin => "64×64(또는 예전 64×32) 크기의 PNG 스킨 파일만 쓸 수 있어요.".into(),
        SkinError::Rejected(401) => "로그인이 만료됐어요. 계정 화면에서 다시 로그인해 주세요.".into(),
        SkinError::Rejected(code) => format!("Minecraft가 요청을 받지 않았어요 (HTTP {code})."),
        SkinError::Unexpected => "Minecraft 응답을 읽지 못했어요.".into(),
        SkinError::File(e) => format!("파일을 저장하지 못했어요 ({e})."),
    }
}

fn account_problem(e: &AccountError) -> String {
    match e {
        AccountError::SignedOut => "로그인이 만료됐어요. 계정 화면에서 다시 로그인해 주세요.".into(),
        AccountError::Auth(auth::AuthError::Network(_)) => "인터넷 연결을 확인하고 다시 시도해 주세요.".into(),
        e => format!("로그인을 확인하지 못했어요 ({e})."),
    }
}

/// Problems from a change, before or after signing in
enum ChangeError {
    Account(AccountError),
    Skin(SkinError),
}

impl ChangeError {
    fn text(&self) -> String {
        match self {
            ChangeError::Account(e) => account_problem(e),
            ChangeError::Skin(e) => skin_problem(e),
        }
    }
}

/// Signs in again quietly (refresh token) and runs one change with the fresh access token
fn with_session(
    uuid: &str,
    change: impl FnOnce(&str) -> Result<Option<skins::Skin>, SkinError>,
) -> Result<Option<skins::Skin>, ChangeError> {
    let client_id = auth::client_id().ok_or(ChangeError::Account(AccountError::Auth(auth::AuthError::NotConfigured)))?;
    let session = accounts::os_store(&boot().dirs).resume(client_id, uuid).map_err(ChangeError::Account)?;
    change(&session.access_token).map_err(ChangeError::Skin)
}

fn read_skin_file(path: &Path) -> Result<Vec<u8>, String> {
    let png = std::fs::read(path).map_err(|_| "파일을 열지 못했어요.".to_owned())?;
    skins::check_skin_png(&png).map_err(|e| skin_problem(&e))?;
    Ok(png)
}

#[derive(PartialEq)]
pub struct SkinPage {
    pub p: Palette,
    pub reduce_motion: bool,
    pub state: AppState,
}

impl Component for SkinPage {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let enter = use_enter(self.reduce_motion);
        let mut yaw = use_state(|| -0.55f32);
        let mut pitch = use_state(|| 0.22f32);
        let mut outer = use_state(|| true);
        // a chosen file shown before it is applied: (PNG bytes, pixels with the chosen arm model)
        let mut preview = use_state(|| None::<(Vec<u8>, SkinPixels)>);
        let mut status = use_state(|| Status::Idle);
        let mut confirm_reset = use_state(|| false);

        let Some(account) = state.accounts.read().active_account().cloned() else {
            let mut go = state.page;
            return page(
                p,
                enter,
                "스킨",
                None,
                card(p)
                    .child(label().text("로그인하면 내 스킨을 3D로 보고 바꿀 수 있어요.").color(p.text))
                    .child(PrimaryButton { p, text: "계정 화면으로", enabled: true, on_press: EventHandler::new(move |_| go.set(Page::Account)) }),
            )
            .into_element();
        };
        let uuid = account.uuid.clone();
        let current = state.skins.read().get(&uuid).cloned();
        let previewing = preview.read().clone();
        let shown = previewing.as_ref().map(|(_, s)| s.clone()).or_else(|| current.clone());
        let slim = shown.as_ref().is_some_and(|s| s.slim);
        let busy = matches!(*status.read(), Status::Busy(_));

        // a chosen or dropped PNG becomes the preview (nothing is sent yet)
        let mut show_file = move |path: PathBuf| match read_skin_file(&path) {
            Ok(png) => match SkinPixels::decode(&png, slim) {
                Some(pixels) => {
                    preview.set(Some((png, pixels)));
                    status.set(Status::Done("미리 보기예요. \"계정에 적용\"을 눌러야 계정 스킨이 바뀌어요.".into()));
                }
                None => status.set(Status::Failed(skin_problem(&SkinError::NotASkin))),
            },
            Err(text) => status.set(Status::Failed(text)),
        };

        let finish = {
            let uuid = uuid.clone();
            move |result: Result<Option<skins::Skin>, ChangeError>, done: &'static str| {
                let mut skins = state.skins;
                match result {
                    Ok(skin) => {
                        let mut map = skins.peek().clone();
                        match skin.and_then(|s| SkinPixels::decode(&s.png, s.info.slim)) {
                            Some(pixels) => map.insert(uuid.clone(), pixels),
                            None => map.remove(&uuid),
                        };
                        skins.set(map);
                        preview.set(None);
                        status.set(Status::Done(done.into()));
                    }
                    Err(e) => status.set(Status::Failed(e.text())),
                }
            }
        };

        let apply = {
            let uuid = uuid.clone();
            let finish = finish.clone();
            move |_| {
                let Some((png, pixels)) = preview.peek().clone() else { return };
                status.set(Status::Busy("계정에 적용하는 중…"));
                let uuid = uuid.clone();
                let mut finish = finish.clone();
                background(
                    move || with_session(&uuid, |token| skins::upload(&boot().dirs, &uuid, token, &png, pixels.slim)),
                    move |r| finish(r, "계정 스킨을 바꿨어요. 게임과 서버에는 다음 접속부터 보여요."),
                );
            }
        };

        let set_arms = {
            let uuid = uuid.clone();
            let finish = finish.clone();
            move |want_slim: bool| {
                let chosen = preview.peek().clone();
                if let Some((png, pixels)) = chosen {
                    preview.set(Some((png, SkinPixels { slim: want_slim, ..pixels })));
                    return;
                }
                if current_slim(&state, &uuid) == Some(want_slim) {
                    return;
                }
                let Some(url) = skins::cached(&boot().dirs, &uuid).and_then(|s| s.info.url) else {
                    status.set(Status::Failed("기본 스킨은 팔 모양만 바꿀 수 없어요. 스킨 파일을 먼저 골라 주세요.".into()));
                    return;
                };
                status.set(Status::Busy("팔 모양을 바꾸는 중…"));
                let uuid = uuid.clone();
                let mut finish = finish.clone();
                background(
                    move || with_session(&uuid, |token| skins::set_model(&boot().dirs, &uuid, token, &url, want_slim)),
                    move |r| finish(r, "팔 모양을 바꿨어요."),
                );
            }
        };
        let set_arms_classic = {
            let mut set_arms = set_arms.clone();
            move |_| set_arms(false)
        };
        let set_arms_slim = {
            let mut set_arms = set_arms.clone();
            move |_| set_arms(true)
        };

        let reset = {
            let uuid = uuid.clone();
            let finish = finish.clone();
            move |_| {
                if !*confirm_reset.peek() {
                    confirm_reset.set(true);
                    status.set(Status::Done("한 번 더 누르면 계정 스킨이 기본 스킨으로 돌아가요.".into()));
                    return;
                }
                confirm_reset.set(false);
                status.set(Status::Busy("기본 스킨으로 되돌리는 중…"));
                let uuid = uuid.clone();
                let mut finish = finish.clone();
                background(
                    move || with_session(&uuid, |token| skins::reset(&boot().dirs, &uuid, token)),
                    move |r| finish(r, "기본 스킨으로 되돌렸어요."),
                );
            }
        };

        // the PNG being looked at: the preview, otherwise the saved current skin
        let shown_png = {
            let uuid = uuid.clone();
            move || preview.peek().as_ref().map(|(png, _)| png.clone()).or_else(|| skins::cached(&boot().dirs, &uuid).map(|s| s.png))
        };

        let pick = move |_| {
            if let Some(path) = rfd::FileDialog::new().add_filter("PNG 스킨", &["png"]).set_title("스킨 파일 고르기").pick_file() {
                show_file(path);
            }
        };

        let save_as = {
            let shown_png = shown_png.clone();
            let name = account.name.clone();
            move |_| {
                let Some(png) = shown_png() else {
                    status.set(Status::Failed("저장할 스킨이 없어요.".into()));
                    return;
                };
                let dialog = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(format!("{name}.png"));
                if let Some(path) = dialog.save_file() {
                    match std::fs::write(&path, png) {
                        Ok(()) => status.set(Status::Done("스킨 파일을 저장했어요.".into())),
                        Err(_) => status.set(Status::Failed("파일을 저장하지 못했어요.".into())),
                    }
                }
            }
        };

        let edit = {
            let shown_png = shown_png.clone();
            let uuid = uuid.clone();
            move |_| {
                let Some(png) = shown_png() else {
                    status.set(Status::Failed("편집할 스킨이 없어요. 스킨 파일을 먼저 골라 주세요.".into()));
                    return;
                };
                let file = editing_file(&uuid);
                let written = file.parent().map(std::fs::create_dir_all).transpose().and_then(|_| std::fs::write(&file, png));
                match written {
                    Ok(()) => {
                        // opens with the system's default image app
                        open_file(&file);
                        status.set(Status::Done(
                            "이미지 편집기에서 고친 뒤 저장하고 \"편집한 파일 불러오기\"를 눌러 주세요.".into(),
                        ));
                    }
                    Err(_) => status.set(Status::Failed("편집용 파일을 만들지 못했어요.".into())),
                }
            }
        };
        let reload_edit = {
            let uuid = uuid.clone();
            move |_| show_file(editing_file(&uuid))
        };
        let has_edit_file = editing_file(&uuid).is_file();

        let status_line = match &*status.read() {
            Status::Idle => None,
            Status::Busy(text) => Some(label().text(*text).color(p.muted).into_element()),
            Status::Done(text) => Some(label().text(text.clone()).color(p.key_text).into_element()),
            Status::Failed(text) => Some(label().text(text.clone()).color(p.danger).into_element()),
        };

        let view_button = move |text: &'static str, to: f32| {
            small_button(p, text, EventHandler::new(move |_| {
                yaw.set(to);
                pitch.set(0.22);
            }))
        };
        let model_chip = move |text: &'static str, on: bool, handler: EventHandler<()>| {
            rect()
                .padding(Gaps::new_symmetric(7., 14.))
                .corner_radius(99.)
                .background(if on { p.key_soft } else { p.surface_2 })
                .on_press(move |_| handler.call(()))
                .child(label().text(text).font_size(13.).color(if on { p.key_text } else { p.text }))
        };

        let viewer = card(p)
            .width(Size::px(380.))
            .spacing(12.)
            .child(SkinViewer {
                p,
                skin: shown.clone(),
                yaw,
                pitch,
                outer: *outer.read(),
                height: 420.,
                on_drop: EventHandler::new(move |path: PathBuf| show_file(path)),
            })
            .child(label().text("끌어서 돌려 보세요. PNG 파일을 여기에 놓아도 돼요.").font_size(12.5).color(p.muted))
            .child(
                rect()
                    .horizontal()
                    .spacing(8.)
                    .child(view_button("앞", -0.55))
                    .child(view_button("옆", -std::f32::consts::FRAC_PI_2))
                    .child(view_button("뒤", std::f32::consts::PI - 0.55))
                    .child(small_button(
                        p,
                        if *outer.read() { "겉 레이어 숨기기" } else { "겉 레이어 보기" },
                        EventHandler::new(move |_| {
                            let next = !*outer.peek();
                            outer.set(next);
                        }),
                    )),
            );

        let controls = rect()
            .width(Size::flex(1.))
            .spacing(14.)
            .child(
                card(p).child(
                    rect()
                        .horizontal()
                        .cross_align(Alignment::Center)
                        .spacing(12.)
                        .child(face(p, current.clone(), 44.))
                        .child(
                            rect()
                                .spacing(4.)
                                .child(label().text(account.name.clone()).font_size(17.).font_weight(FontWeight::SEMI_BOLD).color(p.text))
                                .child(if previewing.is_some() {
                                    chip(p, "미리 보기 중", true).into_element()
                                } else {
                                    label()
                                        .text(if current.is_some() { "지금 계정 스킨" } else { "기본 스킨 (얼굴은 표시되지 않아요)" })
                                        .font_size(12.5)
                                        .color(p.muted)
                                        .into_element()
                                }),
                        ),
                ),
            )
            .child(section_title(p, "팔 모양"))
            .child(
                card(p)
                    .child(
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .child(model_chip("클래식 (4픽셀)", shown.is_some() && !slim, EventHandler::new(set_arms_classic)))
                            .child(model_chip("슬림 (3픽셀)", slim, EventHandler::new(set_arms_slim))),
                    )
                    .child(
                        label()
                            .text(if previewing.is_some() { "미리 보기에 적용돼요." } else { "누르면 바로 계정에 적용돼요." })
                            .font_size(12.5)
                            .color(p.muted),
                    ),
            )
            .child(section_title(p, "스킨 바꾸기"))
            .child(
                card(p)
                    .child(
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .child(small_button(p, "PNG 파일 고르기", EventHandler::new(pick)))
                            .child(small_button(p, "이미지 편집기로 열기", EventHandler::new(edit)))
                            .children(has_edit_file.then(|| small_button(p, "편집한 파일 불러오기", EventHandler::new(reload_edit)).into_element())),
                    )
                    .children(previewing.is_some().then(|| {
                        rect()
                            .horizontal()
                            .spacing(8.)
                            .child(PrimaryButton { p, text: "계정에 적용", enabled: !busy, on_press: EventHandler::new(apply) })
                            .child(small_button(p, "미리 보기 취소", EventHandler::new(move |_| {
                                preview.set(None);
                                status.set(Status::Idle);
                            })))
                            .into_element()
                    }))
                    .children(status_line),
            )
            .child(section_title(p, "기타"))
            .child(
                card(p).child(
                    rect()
                        .horizontal()
                        .spacing(8.)
                        .child(small_button(p, "PNG로 저장", EventHandler::new(save_as)))
                        .child(small_button(
                            p,
                            if *confirm_reset.read() { "정말 되돌리기" } else { "기본 스킨으로 되돌리기" },
                            EventHandler::new(reset),
                        )),
                ),
            );

        page(
            p,
            enter,
            "스킨",
            Some("내 마인크래프트 스킨을 3D로 보고, 파일을 골라 바꿀 수 있어요."),
            rect().width(Size::fill()).horizontal().content(Content::Flex).spacing(18.).child(viewer).child(controls),
        )
        .into_element()
    }
}

fn current_slim(state: &AppState, uuid: &str) -> Option<bool> {
    state.skins.read().get(uuid).map(|s| s.slim)
}
