//! The Play button for Java servers (L2): client manifest → game files → sign-in → launch.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;

use dl_core::{
    accounts::{self, AccountError},
    assets,
    auth::{self, AuthError},
    distribution::{self, Distribution, Server},
    game::{self, GameDirs, GameError, LaunchInput},
    game_window::{self, Opening},
    sync::{self, SyncError},
};
use freya::prelude::*;

use crate::{
    app::{AppState, ServerList, background, list_source, show_servers},
    boot,
    memory_view::MemoryWarning,
};

/// Counts the games started, so an older one that closes does not end the state of the newest
static GAMES: AtomicU64 = AtomicU64::new(0);

/// A game without a window for this long is not waited for any more: Play works again
const OPENING_MAX: Duration = Duration::from_secs(5 * 60);

/// Largest client manifest the launcher reads
const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum PlayState {
    Idle,
    /// Is there a newer launcher? (before anything else)
    CheckingLauncher,
    /// Checking files (no size known yet)
    Checking,
    Downloading { done: u64, total: u64 },
    /// Running a mod loader's official installer (its name)
    Installing(String),
    /// Server's mods and settings (files done, total)
    Syncing { done: usize, total: usize },
    SigningIn,
    /// The game process started, and its window is not there yet
    Opening,
    /// The game is on screen
    Started,
    /// Not an error: Mojang has not approved the app yet, files are ready
    Waiting(String),
    Failed(String),
}

impl PlayState {
    pub fn busy(&self) -> bool {
        matches!(self, Self::CheckingLauncher | Self::Checking | Self::Downloading { .. } | Self::Installing(_) | Self::Syncing { .. } | Self::SigningIn | Self::Opening)
    }

    /// A game started here is running
    pub fn in_game(&self) -> bool {
        matches!(self, Self::Opening | Self::Started)
    }
}

enum PlayError {
    NoAccount,
    Manifest(String),
    Sync(SyncError),
    Game(GameError),
    Account(AccountError),
    Spawn(String),
    /// Not an error: the player is asked first, and the next Play starts
    Memory(Box<MemoryWarning>),
}

fn text(e: &PlayError) -> PlayState {
    let failed = |s: &str| PlayState::Failed(s.to_owned());
    match e {
        PlayError::NoAccount => PlayState::Waiting(
            "게임 파일은 모두 준비됐어요. 계정 화면에서 Microsoft 계정으로 로그인하면 실행할 수 있어요.".into(),
        ),
        PlayError::Manifest(m) => PlayState::Failed(format!("서버의 게임 구성을 불러오지 못했어요 ({m}).")),
        PlayError::Sync(SyncError::Download { path, .. }) => PlayState::Failed(format!("서버 파일({path})을 받지 못했어요. 잠시 뒤 다시 시도해 주세요.")),
        // the player asked for it: back to idle, not an error
        PlayError::Memory(_) | PlayError::Sync(SyncError::Cancelled) | PlayError::Game(GameError::Cancelled) => PlayState::Idle,
        PlayError::Sync(e) => PlayState::Failed(format!("서버 파일을 맞추지 못했어요 ({e}).")),
        PlayError::Game(GameError::Network(_)) => failed("게임 파일을 받지 못했어요. 인터넷 연결을 확인하고 다시 시도해 주세요."),
        PlayError::Game(GameError::Checksum(f)) => PlayState::Failed(format!("받은 파일({f})이 공식 파일과 달라요. 다시 시도해 주세요.")),
        PlayError::Game(GameError::NoRuntime) => failed("이 PC에 맞는 자바 런타임이 없어요."),
        PlayError::Game(GameError::UnknownVersion(v)) => PlayState::Failed(format!("Minecraft {v} 버전을 찾지 못했어요.")),
        PlayError::Game(GameError::LoaderInstall(name, _)) => {
            PlayState::Failed(format!("{name} 설치 파일이 설치를 끝내지 못했어요. 인터넷 연결을 확인하고 다시 시도해 주세요."))
        }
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

/// The same server in the list as it is now. `None`: the administrator took it out.
fn newest(server: &Server, now: &Distribution) -> Option<Server> {
    now.servers.iter().find(|s| s.id == server.id).cloned()
}

/// Play: the list is read again first, so a launcher left open never starts the game with what
/// was published before. When it cannot be read, the list on screen is good enough.
pub fn start(state: AppState, server: Server, cancel: Arc<AtomicBool>) {
    let mut play = state.play;
    if play.peek().busy() {
        return;
    }
    play.set(PlayState::Checking);
    let Ok(source) = list_source(state) else { return launch(state, server, cancel) };
    background(
        move || distribution::load_newest(&boot().dirs, &source),
        move |list| {
            if cancel.swap(false, Ordering::Relaxed) {
                return play.set(PlayState::Idle);
            }
            let Ok(loaded) = list else { return launch(state, server, cancel) };
            let now = newest(&server, &loaded.distribution);
            let same = matches!(&*state.servers.peek(), ServerList::Ready(shown)
                // a list shown with "no internet" is replaced even when nothing else changed
                if shown.stale_because.is_none() && shown.distribution == loaded.distribution);
            if !same {
                show_servers(state, loaded);
            }
            match now {
                Some(server) => launch(state, server, cancel),
                None => play.set(PlayState::Failed(format!("{} 서버가 목록에서 빠졌어요. 다른 서버를 골라 주세요.", server.name))),
            }
        },
    );
}

/// Starts preparing and launching. Progress and the result land in `state.play`.
fn launch(state: AppState, server: Server, cancel: Arc<AtomicBool>) {
    let mut play = state.play;
    let (chosen_memory, noted) = {
        let s = state.settings.read();
        (s.chosen_memory(), s.memory_noted.clone())
    };
    let told = state.memory_told.read().clone();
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
        move || -> Result<std::process::Child, PlayError> {
            let stopped = || if flag.load(Ordering::Relaxed) { Err(PlayError::Sync(SyncError::Cancelled)) } else { Ok(()) };
            let dirs = &boot().dirs;
            let bytes = assets::fetch_verified(dirs, &channel.manifest, MAX_MANIFEST_BYTES)
                .map_err(|e| PlayError::Manifest(e.to_string()))?;
            let manifest = sync::parse_client_manifest(&bytes, &channel.manifest.location).map_err(PlayError::Sync)?;
            // before any download: would the game get the memory this server asks for?
            let (memory_mb, warning) = MemoryWarning::check(&server.id, &server.name, chosen_memory, manifest.memory);
            if let Some(warning) = warning.filter(|w| !w.told(&told, &noted)) {
                return Err(PlayError::Memory(Box::new(warning)));
            }
            let gdirs = GameDirs::new(dirs);
            // Download hosts are not asked about (decision E-016): the player chose this
            // administrator's server list, and every file is checked against its size and hash.
            let progress = |done: u64, total: u64| {
                let _ = tx.unbounded_send(if total == 0 { PlayState::Checking } else { PlayState::Downloading { done, total } });
            };
            let loader = manifest
                .loader
                .as_ref()
                .and_then(|(kind, v)| Some(game::Loader { kind: game::LoaderKind::parse(kind)?, version: v.as_deref() }));
            let installing = |name: &str| {
                let _ = tx.unbounded_send(PlayState::Installing(name.to_owned()));
            };
            let prepared = game::prepare(&gdirs, &manifest.minecraft_version, loader, &server.id, &progress, &installing, &flag)
                .map_err(PlayError::Game)?;
            // the server's mods and settings (L3)
            let game_dir = gdirs.instance(&server.id);
            let groups = sync::enabled_groups(&game_dir, &manifest);
            let sync_progress = |done: usize, total: usize| {
                if total > 0 {
                    let _ = tx.unbounded_send(PlayState::Syncing { done, total });
                }
            };
            sync::apply(dirs, &game_dir, &manifest, &groups, &sync_progress, &flag).map_err(PlayError::Sync)?;
            stopped()?;
            let account = account.ok_or(PlayError::NoAccount)?;
            let _ = tx.unbounded_send(PlayState::SigningIn);
            let client_id = auth::client_id().ok_or(PlayError::Account(AccountError::Auth(AuthError::NotConfigured)))?;
            let session = accounts::os_store(dirs).resume(client_id, &account.uuid).map_err(PlayError::Account)?;
            stopped()?;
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
                .map_err(|e| PlayError::Spawn(e.to_string()))
        },
        move |result| {
            cancel.store(false, Ordering::Relaxed);
            play.set(match result {
                Ok(game) => {
                    follow(state, game);
                    PlayState::Opening
                }
                Err(PlayError::Memory(warning)) => {
                    warning.open(state);
                    PlayState::Idle
                }
                Err(e) => text(&e),
            })
        },
    );
}

/// From the started process to its end: the launcher stays on screen until the game has a window,
/// steps aside while it runs ("게임 중 런처 숨기기") and comes back after it.
fn follow(state: AppState, mut game: std::process::Child) {
    let mut play = state.play;
    let this = GAMES.fetch_add(1, Ordering::Relaxed) + 1;
    background(
        move || {
            let opening = game_window::wait(&mut game, OPENING_MAX);
            (game, opening)
        },
        move |(mut game, opening)| {
            if opening == Opening::Ended {
                return play.set(PlayState::Failed(
                    "게임이 창을 띄우기 전에 꺼졌습니다. 다시 시도해 주세요. 계속되면 서버 관리자에게 알려 주세요.".into(),
                ));
            }
            // only what the launcher hid itself is shown again
            let hidden = Arc::new(AtomicBool::new(false));
            if let Opening::Shown(window) = opening
                && state.settings.peek().hide_while_playing
            {
                let hidden = hidden.clone();
                Platform::get().with_window(Platform::window_id(), move |w| {
                    if w.is_minimized() != Some(true) {
                        window.to_front();
                        w.set_minimized(true);
                        hidden.store(true, Ordering::Relaxed);
                    }
                });
            }
            play.set(PlayState::Started);
            // ends with the game: the status, slides and updates go on
            background(
                move || game_window::wait_for_end(&mut game),
                move |looking| {
                    if GAMES.load(Ordering::Relaxed) != this {
                        return;
                    }
                    if *play.peek() == PlayState::Started {
                        play.set(PlayState::Idle);
                    }
                    if hidden.load(Ordering::Relaxed) {
                        Platform::get().with_window(Platform::window_id(), move |w| {
                            if w.is_minimized() == Some(true) {
                                w.set_minimized(false);
                                // a player who is busy with another program is not interrupted
                                if looking {
                                    game_window::raise_launcher();
                                }
                            }
                        });
                    }
                },
            );
        },
    );
}

/// Which Bedrock game versions a server takes, for the warning before the game opens
#[derive(Debug, Clone, PartialEq)]
pub enum BedrockVersions {
    /// What the server answered in its status (a Bedrock server)
    Exactly(Option<String>),
    /// Crossplay range from the server list (`bedrock.versions`, MANIFEST_V1 §7.6)
    Range(Option<String>, Option<String>),
}

/// What opening Bedrock did, worked out off the UI thread
enum BedrockResult {
    NotInstalled { store_opened: bool },
    Opened { listed: bool, running: bool, version_note: Option<String> },
    Failed(String),
}

/// Bedrock Play on Windows (L4): put the server into the game's Servers tab, then open the game.
/// The launcher never changes the game itself. The address also goes to the clipboard so the
/// player can add it by hand when the list could not be written.
pub fn start_bedrock(state: AppState, name: String, host: String, port: u16, versions: BedrockVersions) {
    use dl_core::bedrock;
    let mut play = state.play;
    play.set(PlayState::Checking);
    let address = format!("{host}:{port}");
    let shown = bedrock::list_name(&name);
    background(
        move || {
            let Some(install) = bedrock::installed() else {
                return BedrockResult::NotInstalled { store_opened: bedrock::open(bedrock::STORE_LINK).is_ok() };
            };
            let fits = match &versions {
                BedrockVersions::Exactly(v) => v.as_deref().is_none_or(|v| bedrock::same_version(&install.version, v)),
                BedrockVersions::Range(min, max) => bedrock::in_range(&install.version, min.as_deref(), max.as_deref()),
            };
            let version_note = (!fits).then(|| {
                let wanted = match &versions {
                    BedrockVersions::Exactly(v) => v.clone().unwrap_or_default(),
                    BedrockVersions::Range(min, max) => {
                        format!("{} ~ {}", min.as_deref().unwrap_or(""), max.as_deref().unwrap_or("")).trim().to_owned()
                    }
                };
                format!("이 PC의 게임은 {}이고 서버는 {wanted}이라 접속이 안 될 수 있어요. Microsoft Store에서 게임을 업데이트해 보세요.", install.version)
            });
            // the game reads its list only when it starts, and may write it back when it closes
            let running = bedrock::running();
            let mut listed = false;
            if !running {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                for folder in bedrock::data_folder().map(|d| bedrock::user_folders(&d)).unwrap_or_default() {
                    listed |= bedrock::add_server(&folder, &name, &host, port, now).is_ok();
                }
            }
            match bedrock::launch() {
                Ok(()) => BedrockResult::Opened { listed, running, version_note },
                Err(e) => BedrockResult::Failed(e.to_string()),
            }
        },
        move |result| {
            let _ = Clipboard::set(address.clone());
            play.set(match result {
                BedrockResult::NotInstalled { store_opened } => PlayState::Failed(if store_opened {
                    "이 PC에 Minecraft for Windows(Bedrock)가 없어요. 열린 Microsoft Store에서 설치한 뒤 다시 눌러 주세요.".into()
                } else {
                    "이 PC에 Minecraft for Windows(Bedrock)가 없어요. Microsoft Store에서 설치한 뒤 다시 눌러 주세요.".into()
                }),
                BedrockResult::Failed(e) => PlayState::Failed(format!("게임을 열지 못했어요 ({e}).")),
                BedrockResult::Opened { listed, running, version_note } => {
                    let first = if listed {
                        format!("게임을 열었어요. 서버 탭에서 \"{shown}\"를 눌러 접속하세요.")
                    } else if running {
                        format!("게임이 이미 켜져 있어요. 서버 탭 → 서버 추가에 주소 {address}를 붙여 넣으세요(복사해 뒀어요).")
                    } else {
                        format!("게임을 열었어요. 서버 탭 → 서버 추가에 주소 {address}를 붙여 넣으세요(복사해 뒀어요).")
                    };
                    PlayState::Waiting(match version_note {
                        Some(n) => format!("{first} {n}"),
                        None => first,
                    })
                }
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use dl_core::distribution::Location;

    fn list(bytes: &str) -> Distribution {
        distribution::parse(bytes.as_bytes(), &Location::File("list.json".into())).unwrap()
    }

    #[test]
    fn play_takes_the_server_from_the_newest_list() {
        let example = include_str!("../../dl-core/tests/fixtures/distribution.json");
        let before = list(example).servers[0].clone();
        let after = list(&example.replace("25565", "25570"));
        assert_ne!(after.servers[0], before);
        assert_eq!(newest(&before, &after), Some(after.servers[0].clone()));
        let gone = Distribution { servers: Vec::new(), ..after };
        assert_eq!(newest(&before, &gone), None);
    }
}
