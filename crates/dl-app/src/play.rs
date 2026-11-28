//! The Play button for Java servers (L2): client manifest → game files → sign-in → launch.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use dl_core::{
    accounts::{self, AccountError},
    assets,
    auth::{self, AuthError},
    distribution::Server,
    game::{self, GameDirs, GameError, LaunchInput},
    sync::{self, SyncError},
};
use freya::prelude::*;

use crate::{app::{AppState, background}, boot};

/// Largest client manifest the launcher reads
const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum PlayState {
    Idle,
    /// Checking files (no size known yet)
    Checking,
    Downloading { done: u64, total: u64 },
    /// Server's mods and settings (files done, total)
    Syncing { done: usize, total: usize },
    SigningIn,
    /// The game process started
    Started,
    /// Not an error: Mojang has not approved the app yet, files are ready
    Waiting(String),
    /// The server's files come from hosts the player has not allowed yet (MANIFEST_V1 §2.8)
    ConfirmHosts(Vec<String>),
    Failed(String),
}

impl PlayState {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading { .. } | Self::Syncing { .. } | Self::SigningIn)
    }
}

enum PlayError {
    NoAccount,
    Manifest(String),
    Sync(SyncError),
    ConfirmHosts(Vec<String>),
    Game(GameError),
    Account(AccountError),
    Spawn(String),
}

fn text(e: &PlayError) -> PlayState {
    let failed = |s: &str| PlayState::Failed(s.to_owned());
    match e {
        PlayError::ConfirmHosts(hosts) => PlayState::ConfirmHosts(hosts.clone()),
        PlayError::NoAccount => PlayState::Waiting(
            "게임 파일은 모두 준비됐어요. 계정 화면에서 Microsoft 계정으로 로그인하면 실행할 수 있어요.".into(),
        ),
        PlayError::Manifest(m) => PlayState::Failed(format!("서버의 게임 구성을 불러오지 못했어요 ({m}).")),
        PlayError::Sync(SyncError::Download { path, .. }) => PlayState::Failed(format!("서버 파일({path})을 받지 못했어요. 잠시 뒤 다시 시도해 주세요.")),
        PlayError::Sync(SyncError::Cancelled) => failed("취소했어요."),
        PlayError::Sync(e) => PlayState::Failed(format!("서버 파일을 맞추지 못했어요 ({e}).")),
        PlayError::Game(GameError::Network(_)) => failed("게임 파일을 받지 못했어요. 인터넷 연결을 확인하고 다시 시도해 주세요."),
        PlayError::Game(GameError::Checksum(f)) => PlayState::Failed(format!("받은 파일({f})이 공식 파일과 달라요. 다시 시도해 주세요.")),
        PlayError::Game(GameError::Cancelled) => failed("취소했어요."),
        PlayError::Game(GameError::NoRuntime) => failed("이 PC에 맞는 자바 런타임이 없어요."),
        PlayError::Game(GameError::UnknownVersion(v)) => PlayState::Failed(format!("Minecraft {v} 버전을 찾지 못했어요.")),
        PlayError::Game(e) => PlayState::Failed(format!("게임을 준비하지 못했어요 ({e}).")),
        PlayError::Account(AccountError::Auth(AuthError::NotApproved)) => PlayState::Waiting(
            "게임 파일은 모두 준비됐어요. 이 런처가 Minecraft 로그인 승인을 받으면 바로 실행할 수 있어요.".into(),
        ),
        PlayError::Account(AccountError::SignedOut) => failed("로그인이 만료됐어요. 계정 화면에서 다시 로그인해 주세요."),
        PlayError::Account(AccountError::Auth(AuthError::NotConfigured)) => {
            failed("이 빌드에는 Microsoft 로그인이 설정되지 않았어요.")
        }
        PlayError::Account(AccountError::Auth(AuthError::NoGame)) => failed("이 계정에는 Minecraft: Java Edition이 없어요."),
        PlayError::Account(AccountError::Auth(AuthError::Network(_))) => failed("인터넷 연결을 확인하고 다시 시도해 주세요."),
        PlayError::Account(e) => PlayState::Failed(format!("로그인을 확인하지 못했어요 ({e}).")),
        PlayError::Spawn(e) => PlayState::Failed(format!("게임을 실행하지 못했어요 ({e}).")),
    }
}

/// Starts preparing and launching. Progress and the result land in `state.play`.
pub fn start(state: AppState, server: Server, cancel: Arc<AtomicBool>) {
    let mut play = state.play;
    let (memory_mb, hide) = {
        let s = state.settings.read();
        (s.game_memory_mb.clamp(1024, 32_768), s.hide_while_playing)
    };
    // Files can be prepared before signing in; the account is checked right before launching
    let account = state.accounts.read().active_account().cloned();
    let Some(channel) = server.channels.get(server.default_channel).cloned() else {
        play.set(PlayState::Failed("이 서버에는 게임 구성이 없어요.".into()));
        return;
    };
    play.set(PlayState::Checking);
    let (tx, mut rx) = futures_channel::mpsc::unbounded::<PlayState>();
    spawn(async move {
        use futures_util::StreamExt;
        while let Some(update) = rx.next().await {
            play.set(update);
        }
    });
    let flag = cancel.clone();
    background(
        move || -> Result<(), PlayError> {
            let dirs = &boot().dirs;
            let bytes = assets::fetch_verified(dirs, &channel.manifest, MAX_MANIFEST_BYTES)
                .map_err(|e| PlayError::Manifest(e.to_string()))?;
            let manifest = sync::parse_client_manifest(&bytes, &channel.manifest.location).map_err(PlayError::Sync)?;
            let gdirs = GameDirs::new(dirs);
            // ask before downloading from hosts this server has not used before
            let hosts = sync::unknown_hosts(&gdirs.instance(&server.id), &manifest, &channel.manifest.location);
            if !hosts.is_empty() {
                return Err(PlayError::ConfirmHosts(hosts));
            }
            let progress = |done: u64, total: u64| {
                let _ = tx.unbounded_send(if total == 0 { PlayState::Checking } else { PlayState::Downloading { done, total } });
            };
            let fabric = manifest.loader.as_ref().map(|(_, v)| v.as_deref());
            let prepared =
                game::prepare(&gdirs, &manifest.minecraft_version, fabric, &server.id, &progress, &flag).map_err(PlayError::Game)?;
            // the server's mods and settings (L3)
            let game_dir = gdirs.instance(&server.id);
            let groups = sync::enabled_groups(&game_dir, &manifest);
            let sync_progress = |done: usize, total: usize| {
                if total > 0 {
                    let _ = tx.unbounded_send(PlayState::Syncing { done, total });
                }
            };
            sync::apply(dirs, &game_dir, &manifest, &groups, &sync_progress, &flag).map_err(PlayError::Sync)?;
            let account = account.ok_or(PlayError::NoAccount)?;
            let _ = tx.unbounded_send(PlayState::SigningIn);
            let client_id = auth::client_id().ok_or(PlayError::Account(AccountError::Auth(AuthError::NotConfigured)))?;
            let session = accounts::os_store(dirs).resume(client_id, &account.uuid).map_err(PlayError::Account)?;
            let join = format!("{}:{}", server.host, server.port);
            let (program, args, dir) = game::launch_command(&LaunchInput {
                java: &prepared.java,
                version: &prepared.version,
                plan: &prepared.plan,
                dirs: &gdirs,
                server_id: &server.id,
                player_name: &session.profile.name,
                uuid: &session.profile.id,
                access_token: &session.access_token,
                xuid: session.xuid.as_deref(),
                client_id,
                memory_mb,
                join: Some(&join),
            });
            std::process::Command::new(program)
                .args(args)
                .current_dir(dir)
                .spawn()
                .map(|_| ())
                .map_err(|e| PlayError::Spawn(e.to_string()))
        },
        move |result| {
            cancel.store(false, Ordering::Relaxed);
            if result.is_ok() && hide {
                // "게임 중 런처 숨기기": get out of the way while the game runs
                let platform = Platform::get();
                platform.with_window(Platform::window_id(), |w| w.set_minimized(true));
            }
            play.set(match result {
                Ok(()) => PlayState::Started,
                Err(e) => text(&e),
            })
        },
    );
}
