//! Window root: borderless window with its own title bar, the chosen server's banner
//! behind every page, the server list, server status, notices and the current page.

use std::collections::HashMap;

use bytes::Bytes;
use dl_core::{
    Settings, ThemePreference, assets,
    distribution::{self, Loaded, Location, Server, Source},
    notices::{self, Doc, Notice},
    maintenance::Maintenance,
    status::{self, Status},
};
use freya::prelude::*;

use crate::{boot, home, notice_view, pages, palette::Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Skin,
    Settings,
    Account,
}

impl Page {
    const TABS: [Page; 3] = [Page::Home, Page::Skin, Page::Settings];

    fn label(self) -> &'static str {
        match self {
            Page::Home => "서버",
            Page::Skin => "스킨",
            Page::Settings => "설정",
            Page::Account => "계정",
        }
    }
}

/// Height of the top bar; pages leave this much room at the top.
pub const TOP_BAR: f32 = 64.;

/// Stacking of what covers a page. Freya adds one layer per nesting level, so what must stay
/// on top needs more room above the page than its contents are deep.
pub const LAYER_POPUP: i16 = 120;
pub const LAYER_DIALOG: i16 = 180;
pub const LAYER_SPLASH: i16 = 300;

/// Runs blocking work (network, disk) on a thread and hands the result back to the UI.
/// The hand-back belongs to the window, not to the component that asked: a button that
/// disappears while the work runs (the reload button under the loading screen, a picker row
/// once the picker closes) must not cancel it.
pub fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let (tx, rx) = futures_channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    spawn_in_window(async move {
        if let Ok(value) = rx.await {
            done(value);
        }
    });
}

/// State of the server list (decision D-L5: it only comes from the administrator).
#[derive(Debug, Clone)]
pub enum ServerList {
    NotConfigured,
    BadSource(String),
    Loading,
    Failed(String),
    Ready(Box<Loaded>),
}

impl PartialEq for ServerList {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ServerList::Ready(a), ServerList::Ready(b)) => {
                a.distribution == b.distribution && a.fetched_at == b.fetched_at && a.stale_because == b.stale_because
            }
            (ServerList::NotConfigured, ServerList::NotConfigured) | (ServerList::Loading, ServerList::Loading) => true,
            (ServerList::BadSource(a), ServerList::BadSource(b)) | (ServerList::Failed(a), ServerList::Failed(b)) => {
                a == b
            }
            _ => false,
        }
    }
}

/// Live state of one server (only queried when the player looks at it — no idle polling).
#[derive(Debug, Clone, PartialEq)]
pub enum Live {
    Checking,
    Online(Status),
    Offline(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notices {
    None,
    Loading,
    Ready { items: Vec<Notice>, stale: bool },
    Failed(String),
}

/// The notice open over the banner, with its document once loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenNotice {
    pub notice: Notice,
    pub doc: Option<Result<Doc, String>>,
}

/// Everything the pages share. `State` handles are cheap copies.
#[derive(Clone, Copy, PartialEq)]
pub struct AppState {
    pub settings: State<Settings>,
    pub problem: State<Option<String>>,
    pub page: State<Page>,
    pub servers: State<ServerList>,
    /// Background slides per server (MANIFEST_V1 §7.8): the first for every server, all for the chosen one
    pub banners: State<HashMap<String, Vec<Bytes>>>,
    /// Server icons
    pub icons: State<HashMap<String, Bytes>>,
    /// Slide shown now, and a counter that stops older slideshow timers
    pub slide: State<usize>,
    pub slide_gen: State<u64>,
    pub live: State<HashMap<String, Live>>,
    /// Maintenance each server last told about, and when. Kept while it does not answer (it is
    /// often off then)
    pub maintenance: State<HashMap<String, (Maintenance, i64)>>,
    /// Now, for the time left on screen; moves only while a maintenance is shown
    pub clock: State<i64>,
    /// Counter that stops older watch timers, and when the chosen server was last asked
    pub watch_gen: State<u64>,
    pub asked_at: State<i64>,
    pub notices: State<Notices>,
    /// The server `notices` belongs to
    pub notices_of: State<Option<String>>,
    /// Counter that stops older notice refresh timers (a new server or reload starts a new one)
    pub notice_gen: State<u64>,
    pub open_notice: State<Option<OpenNotice>>,
    /// Images inside notices and YouTube thumbnails, by address.
    pub notice_images: State<HashMap<String, Bytes>>,
    pub picker_open: State<bool>,
    /// Signed-in Microsoft accounts (names only; tokens are in the OS credential store)
    pub accounts: State<dl_core::accounts::AccountList>,
    /// Each account's skin (by profile UUID), for the face on the account chip and the skin page
    pub skins: State<HashMap<String, crate::skin::SkinPixels>>,
    /// Play button progress (L2)
    pub play: State<crate::play::PlayState>,
    pub play_cancel: State<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Optional groups of each server's client manifest: (group, on)
    pub options: State<HashMap<String, Vec<(dl_core::sync::OptionalGroup, bool)>>>,
    /// Game memory each server asks for, from its client manifest
    pub wanted_memory: State<HashMap<String, dl_core::memory::Wanted>>,
    /// The "not enough game memory" window, and what it told about in this run (server, amounts)
    pub memory_warning: State<Option<crate::memory_view::MemoryWarning>>,
    pub memory_told: State<Vec<(String, String)>>,
    /// What the last sync of each server changed (from `.dot/last-changes.json` or this run)
    pub changes: State<HashMap<String, dl_core::sync::SavedChanges>>,
    /// The "바뀐 내용" window is open
    pub changes_open: State<bool>,
    /// The start screen covers the launcher until the server list and the chosen server's
    /// icon and banner are there, or `SPLASH_MAX_SECS` have passed
    pub splash: State<bool>,
    /// The first fetch of every server's icon and banner from the web has finished
    pub images_fetched: State<bool>,
    /// The launcher's own update (version chip, update window)
    pub update: State<crate::update_view::UpdateUi>,
}

/// Longest the start screen waits for images that are not kept from an earlier run
pub const SPLASH_MAX_SECS: u64 = 6;

impl AppState {
    /// Moving images may play: not while a game runs or the window is minimized (no work
    /// nobody sees). "움직임 줄이기" is checked where the image is drawn.
    pub fn motion_allowed(&self) -> bool {
        let playing = matches!(*self.play.read(), crate::play::PlayState::Started);
        let size = *Platform::get().current_window().root_size.read();
        !playing && size.width >= 1. && size.height >= 1.
    }

    /// The server the player picked (or the first one).
    pub fn chosen(&self) -> Option<Server> {
        let list = self.servers.read();
        let ServerList::Ready(loaded) = &*list else { return None };
        let servers = &loaded.distribution.servers;
        let want = self.settings.read().last_server.clone();
        want.and_then(|id| servers.iter().find(|s| s.id == id).cloned())
            .or_else(|| servers.first().cloned())
    }

    pub fn reload(self) {
        reload_servers(self);
    }

    pub fn select(self, server: &Server) {
        let id = server.id.clone();
        update_settings(self.settings, self.problem, move |s| s.last_server = Some(id));
        self.refresh_live(server);
        self.watch();
        self.load_notices(server);
        self.load_options(server);
        self.load_slides(server);
        self.load_changes(server);
    }

    /// Reads what the last sync of this server changed (shown under the play button)
    pub fn load_changes(self, server: &Server) {
        let id = server.id.clone();
        background(
            {
                let id = id.clone();
                move || dl_core::sync::last_changes(&dl_core::game::GameDirs::new(&boot().dirs).instance(&id))
            },
            move |saved| {
                let mut all = self.changes;
                if let Some(saved) = saved
                    && !saved.changes.first
                    && !all.peek().contains_key(&id)
                {
                    all.write().insert(id, saved);
                }
            },
        );
    }

    /// Every slide of a server: the copies kept from last time at once, then the fresh ones
    /// (decoration: failures are left out). The first slide comes with the server list.
    pub fn load_slides(self, server: &Server) {
        if server.banners.len() < 2 {
            return;
        }
        let (id, images) = (server.id.clone(), server.banners.clone());
        let (cached_id, cached_images) = (id.clone(), images.clone());
        background(
            move || {
                cached_images
                    .iter()
                    .filter_map(|img| assets::cached_image(&boot().dirs, img).map(Bytes::from))
                    .collect::<Vec<_>>()
            },
            move |slides| {
                // only adds slides not shown yet; never puts an older copy back
                if slides.is_empty() {
                    return;
                }
                let mut banners = self.banners;
                let mut banners = banners.write();
                let entry = banners.entry(cached_id).or_default();
                if slides.len() > entry.len() {
                    let keep = entry.len();
                    entry.extend(slides.into_iter().skip(keep));
                }
            },
        );
        background(
            move || {
                images
                    .iter()
                    .filter_map(|img| assets::fetch_image(&boot().dirs, img).ok().map(Bytes::from))
                    .collect::<Vec<_>>()
            },
            move |slides| {
                let mut banners = self.banners;
                if !slides.is_empty() && banners.peek().get(&id) != Some(&slides) {
                    banners.write().insert(id, slides);
                }
            },
        );
    }

    /// Reads the server's client manifest (verified, cached) for its optional groups and the
    /// game memory it asks for
    pub fn load_options(mut self, server: &Server) {
        let Some(channel) = server.channels.get(server.default_channel).cloned() else { return };
        if server.edition != dl_core::distribution::Edition::Java {
            return;
        }
        let id = server.id.clone();
        background(
            move || {
                let bytes = dl_core::assets::fetch_verified(&boot().dirs, &channel.manifest, 8 * 1024 * 1024).ok()?;
                let manifest = dl_core::sync::parse_client_manifest(&bytes, &channel.manifest.location).ok()?;
                let game_dir = dl_core::game::GameDirs::new(&boot().dirs).instance(&id);
                let on = dl_core::sync::enabled_groups(&game_dir, &manifest);
                Some((id, manifest.memory, manifest.optional_groups.into_iter().map(|g| {
                    let enabled = on.contains(&g.id);
                    (g, enabled)
                }).collect::<Vec<_>>()))
            },
            move |result| {
                if let Some((id, memory, groups)) = result {
                    match memory {
                        Some(wanted) => self.wanted_memory.write().insert(id.clone(), wanted),
                        None => self.wanted_memory.write().remove(&id),
                    };
                    self.options.write().insert(id, groups);
                }
            },
        );
    }

    pub fn refresh_live(mut self, server: &Server) {
        let (id, edition, host, port) = (server.id.clone(), server.edition, server.host.clone(), server.port);
        // a known status stays on screen until the new one arrives, so nothing jumps
        if !self.live.peek().contains_key(&id) {
            self.live.write().insert(id.clone(), Live::Checking);
        }
        self.clock.set_if_modified(status::unix_now());
        if self.chosen().is_some_and(|s| s.id == id) {
            self.asked_at.set(status::unix_now());
        }
        background(
            move || status::query(edition, &host, port),
            move |result| {
                let live = match result {
                    Ok(status) => {
                        let now = status::unix_now();
                        let changed = self.maintenance.peek().get(&id).map(|(m, _)| m) != status.maintenance.as_ref();
                        match status.maintenance.clone() {
                            Some(m) => _ = self.maintenance.write().insert(id.clone(), (m, now)),
                            None if changed => _ = self.maintenance.write().remove(&id),
                            None => {}
                        }
                        if changed {
                            self.clock.set_if_modified(now);
                            self.watch();
                        }
                        Live::Online(status)
                    }
                    Err(e) => Live::Offline(e.to_string()),
                };
                self.live.write().insert(id, live);
            },
        );
    }

    /// The maintenance to show for a server now (running, or starting within a day)
    pub fn maintenance_of(&self, id: &str) -> Option<(Maintenance, i64)> {
        let now = *self.clock.read();
        still_known(self.maintenance.read().get(id), now).map(|m| (m, now))
    }

    /// Keeps the time left moving and asks the chosen server again now and then, so a
    /// maintenance that starts, changes or ends shows up by itself. Replaces an older timer.
    fn watch(mut self) {
        let generation = *self.watch_gen.peek() + 1;
        self.watch_gen.set(generation);
        schedule_watch(self, generation);
    }

    pub fn load_notices(mut self, server: &Server) {
        let generation = *self.notice_gen.peek() + 1;
        self.notice_gen.set(generation);
        // notices already on screen (and an opened one) stay while they are read again
        let same_server = *self.notices_of.peek() == Some(server.id.clone());
        if !same_server {
            self.open_notice.set(None);
            self.notices_of.set(Some(server.id.clone()));
        }
        let Some(source) = server.notices.clone() else {
            return self.notices.set(Notices::None);
        };
        if !(same_server && matches!(*self.notices.peek(), Notices::Ready { .. })) {
            self.notices.set(Notices::Loading);
        }
        let again = source.clone();
        background(
            move || notices::load_index(&boot().dirs, &source),
            move |result| {
                // a newer server or reload asked again meanwhile
                if *self.notice_gen.peek() != generation {
                    return;
                }
                if let Ok((items, _)) = &result {
                    self.load_thumbnails(items);
                }
                let next = match result {
                    Ok((items, stale)) => Notices::Ready { items, stale },
                    Err(e) => Notices::Failed(e.to_string()),
                };
                if *self.notices.peek() != next {
                    self.notices.set(next);
                }
                schedule_notice_refresh(self, generation, again);
            },
        );
    }

    /// Fetches the card thumbnails (C-8) not loaded yet. A failed one just shows the plain card.
    fn load_thumbnails(mut self, items: &[Notice]) {
        let missing: Vec<(String, Location)> = items
            .iter()
            .filter_map(|n| n.image.clone())
            .map(|loc| (loc.to_string(), loc))
            .filter(|(key, _)| !self.notice_images.peek().contains_key(key))
            .collect();
        if missing.is_empty() {
            return;
        }
        background(
            move || {
                missing
                    .into_iter()
                    .filter_map(|(key, loc)| notices::load_image(&loc).ok().map(|b| (key, Bytes::from(b))))
                    .collect::<Vec<_>>()
            },
            move |fetched| self.notice_images.write().extend(fetched),
        );
    }

    pub fn open(mut self, notice: Notice) {
        self.open_notice.set(Some(OpenNotice {
            notice: notice.clone(),
            doc: None,
        }));
        background(
            move || notices::load_body(&notice).map_err(|e| e.to_string()),
            move |doc| {
                let images = doc.as_ref().map(notice_view::image_sources).unwrap_or_default();
                if let Some(open) = &mut *self.open_notice.write() {
                    open.doc = Some(doc);
                }
                let missing: Vec<(String, Location)> = images
                    .into_iter()
                    .filter(|(key, _)| !self.notice_images.peek().contains_key(key))
                    .collect();
                if missing.is_empty() {
                    return;
                }
                background(
                    move || {
                        missing
                            .into_iter()
                            .filter_map(|(key, loc)| notices::load_image(&loc).ok().map(|b| (key, Bytes::from(b))))
                            .collect::<Vec<_>>()
                    },
                    move |fetched| self.notice_images.write().extend(fetched),
                );
            },
        );
    }
}

/// How often the chosen server is asked again: while it is in maintenance, and otherwise
const ASK_IN_MAINTENANCE_SECS: i64 = 30;
const ASK_SECS: i64 = 180;
/// How often to look whether the window is seen again
const UNSEEN_SECS: u64 = 15;

/// A maintenance without a known end is forgotten when the server has been silent this long
const FORGET_SECS: i64 = 3600;

fn still_known(told: Option<&(Maintenance, i64)>, now: i64) -> Option<Maintenance> {
    let (m, heard) = told?;
    (m.is_shown(now) && (m.ends_at.is_some() || now - heard < FORGET_SECS)).then(|| m.clone())
}

/// Nobody looks: a game runs or the window is minimized
fn unseen(state: AppState) -> bool {
    let size = *Platform::get().current_window().root_size.peek();
    matches!(*state.play.peek(), crate::play::PlayState::Started) || size.width < 1. || size.height < 1.
}

fn schedule_watch(mut state: AppState, generation: u64) {
    let Some(server) = state.chosen() else { return };
    let now = status::unix_now();
    let shown = still_known(state.maintenance.peek().get(&server.id), now);
    // unseen: no asking, no moving clock
    let seconds = match &shown {
        _ if unseen(state) => UNSEEN_SECS,
        Some(m) => m.next_change(now).min(ASK_IN_MAINTENANCE_SECS as u64),
        None => ASK_SECS as u64,
    };
    background(
        move || std::thread::sleep(std::time::Duration::from_secs(seconds)),
        move |_| {
            if *state.watch_gen.peek() != generation {
                return;
            }
            if unseen(state) {
                return schedule_watch(state, generation);
            }
            let before = now;
            let now = status::unix_now();
            if shown.is_some() {
                state.clock.set_if_modified(now);
            }
            // just started or just over: ask right away
            let turned = shown.as_ref().is_some_and(|m| m.is_active(before) != m.is_active(now));
            let every = if shown.is_some() { ASK_IN_MAINTENANCE_SECS } else { ASK_SECS };
            if turned || now - *state.asked_at.peek() >= every {
                state.refresh_live(&server);
            }
            schedule_watch(state, generation);
        },
    );
}

/// How often an open launcher looks for new or changed notices
const NOTICE_REFRESH_SECS: u64 = 180;

/// Re-reads the notices list now and then while the launcher is open, so notices the admin
/// publishes show up without a restart. Quiet: the list on screen changes only when the notices
/// changed, and an opened notice stays open. A newer server or reload stops this timer.
fn schedule_notice_refresh(state: AppState, generation: u64, source: Location) {
    background(
        move || std::thread::sleep(std::time::Duration::from_secs(NOTICE_REFRESH_SECS)),
        move |_| {
            if *state.notice_gen.peek() != generation {
                return;
            }
            if unseen(state) {
                return schedule_notice_refresh(state, generation, source);
            }
            let fetch = source.clone();
            background(
                move || notices::load_index(&boot().dirs, &fetch),
                move |result| {
                    let mut current = state.notices;
                    if *state.notice_gen.peek() != generation {
                        return;
                    }
                    if let Ok((items, stale)) = result {
                        let same = matches!(&*current.peek(), Notices::Ready { items: old, .. } if *old == items);
                        if !same {
                            state.load_thumbnails(&items);
                            current.set(Notices::Ready { items, stale });
                        }
                    }
                    schedule_notice_refresh(state, generation, source);
                },
            );
        },
    );
}

/// Moves to the next slide after `seconds`, then again, until a newer timer replaces this one
fn schedule_slide(mut state: AppState, generation: u64, seconds: u64, count: usize) {
    background(
        move || std::thread::sleep(std::time::Duration::from_secs(seconds)),
        move |_| {
            if *state.slide_gen.peek() != generation {
                return;
            }
            if !unseen(state) {
                let next = (*state.slide.peek() + 1) % count;
                state.slide.set(next);
            }
            schedule_slide(state, generation, seconds, count);
        },
    );
}

/// First banner and icon of each server: `(server id, banner, icon)`
type ServerImages = Vec<(String, Option<Bytes>, Option<Bytes>)>;

/// Puts banners and icons on screen. The copies kept from last time (`fresh == false`) only
/// fill empty places, so they never cover a newer image that arrived first; fresh ones replace
/// what is shown when they differ (the picture then dissolves into the new one).
fn apply_images(state: AppState, found: ServerImages, fresh: bool) {
    let (mut banners, mut icons) = (state.banners, state.icons);
    for (id, banner, icon) in found {
        if let Some(bytes) = banner {
            let current = banners.peek().get(&id).and_then(|s| s.first().cloned());
            match current {
                None => {
                    banners.write().entry(id.clone()).or_default().insert(0, bytes);
                }
                Some(old) if fresh && old != bytes => {
                    if let Some(slides) = banners.write().get_mut(&id) {
                        slides[0] = bytes;
                    }
                }
                Some(_) => {}
            }
        }
        if let Some(bytes) = icon {
            let current = icons.peek().get(&id).cloned();
            if current.is_none() || (fresh && current.as_ref() != Some(&bytes)) {
                icons.write().insert(id, bytes);
            }
        }
    }
}

/// Where the server list comes from, or what to show when there is no usable address.
pub fn list_source(state: AppState) -> Result<Source, ServerList> {
    let bad = |e: &dyn std::fmt::Display| ServerList::BadSource(e.to_string());
    match &boot().source {
        Ok(Some(source)) => Ok(source.clone()),
        // nothing fixed by the administrator: the address the player typed (D-L13)
        Ok(None) => match state.settings.peek().distribution.as_deref() {
            Some(typed) => dl_core::distribution::player_source(typed).map_err(|e| bad(&e)),
            None => Err(ServerList::NotConfigured),
        },
        Err(e) => Err(bad(e)),
    }
}

/// Loads the server list, then banners, the chosen server's status and its notices.
/// While a list is already on screen it stays there until the new one arrives (and stays
/// if the new one cannot be loaded), so a reload never blanks the launcher.
pub fn reload_servers(mut state: AppState) {
    let source = match list_source(state) {
        Ok(source) => source,
        Err(problem) => return state.servers.set(problem),
    };
    let shown = matches!(*state.servers.peek(), ServerList::Ready(_));
    if !shown {
        state.servers.set(ServerList::Loading);
    }
    background(
        move || distribution::load(&boot().dirs, &source),
        move |result| {
            let loaded = match result {
                Ok(loaded) => loaded,
                Err(_) if matches!(*state.servers.peek(), ServerList::Ready(_)) => {
                    // keep the list on screen; its notices still get re-read
                    if let Some(server) = state.chosen() {
                        state.load_notices(&server);
                    }
                    return;
                }
                Err(e) => return state.servers.set(ServerList::Failed(e.to_string())),
            };
            show_servers(state, loaded);
        },
    );
}

/// Puts a list on screen, with everything that belongs to it.
pub fn show_servers(mut state: AppState, loaded: Loaded) {
    let wanted: Vec<_> = loaded
        .distribution
        .servers
        .iter()
        .map(|s| (s.id.clone(), s.banners.first().cloned(), s.icon.clone()))
        .collect();
    state.servers.set(ServerList::Ready(Box::new(loaded)));
    if let Some(server) = state.chosen() {
        state.refresh_live(&server);
        state.watch();
        state.load_notices(&server);
        state.load_options(&server);
        state.load_slides(&server);
        state.load_changes(&server);
    }
    // Banners and icons are decoration: failures only mean the gradient or letter stays.
    // The copies kept from last time show at once; the web ones replace them when they differ.
    let cached = wanted.clone();
    background(
        move || {
            let read = |img: Option<dl_core::distribution::Image>| {
                img.and_then(|i| assets::cached_image(&boot().dirs, &i)).map(Bytes::from)
            };
            cached
                .into_iter()
                .map(|(id, banner, icon)| (id, read(banner), read(icon)))
                .collect::<ServerImages>()
        },
        move |found| apply_images(state, found, false),
    );
    background(
        move || {
            let fetch = |img: Option<dl_core::distribution::Image>| {
                img.and_then(|i| assets::fetch_image(&boot().dirs, &i).ok()).map(Bytes::from)
            };
            wanted
                .into_iter()
                .map(|(id, banner, icon)| (id, fetch(banner), fetch(icon)))
                .collect::<ServerImages>()
        },
        move |found| {
            apply_images(state, found, true);
            let mut fetched = state.images_fetched;
            if !*fetched.peek() {
                fetched.set(true);
            }
        },
    );
}

/// Saves the settings and updates the UI. A failed save is shown in Settings.
pub fn update_settings(
    mut settings: State<Settings>,
    mut problem: State<Option<String>>,
    change: impl FnOnce(&mut Settings),
) {
    let mut next = settings.peek().clone();
    change(&mut next);
    match boot().store.save(&next) {
        Ok(()) => problem.set(None),
        Err(e) => problem.set(Some(e.to_string())),
    }
    settings.set(next);
}

/// Opens a folder in the system file manager (only ever on a click).
pub fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Opens a file with the system's default app (only ever on a click).
pub fn open_file(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Opens an https link in the player's browser (only ever on a click).
pub fn open_link(url: &str) {
    if url.starts_with("https://") {
        let _ = webbrowser::open(url);
    }
}

pub fn app() -> impl IntoElement {
    let state = AppState {
        settings: use_state(|| boot().initial.clone()),
        problem: use_state(|| boot().problem.clone()),
        page: use_state(|| Page::Home),
        servers: use_state(|| ServerList::Loading),
        banners: use_state(HashMap::new),
        icons: use_state(HashMap::new),
        slide: use_state(|| 0),
        slide_gen: use_state(|| 0),
        maintenance: use_state(HashMap::new),
        clock: use_state(status::unix_now),
        watch_gen: use_state(|| 0),
        asked_at: use_state(|| 0),
        live: use_state(HashMap::new),
        notices: use_state(|| Notices::None),
        notices_of: use_state(|| None),
        notice_gen: use_state(|| 0),
        open_notice: use_state(|| None),
        notice_images: use_state(HashMap::new),
        picker_open: use_state(|| false),
        accounts: use_state(|| dl_core::accounts::os_store(&boot().dirs).load()),
        skins: use_state(HashMap::new),
        play: use_state(|| crate::play::PlayState::Idle),
        play_cancel: use_state(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))),
        options: use_state(HashMap::new),
        wanted_memory: use_state(HashMap::new),
        memory_warning: use_state(|| None),
        memory_told: use_state(Vec::new),
        changes: use_state(HashMap::new),
        changes_open: use_state(|| false),
        splash: use_state(|| true),
        images_fetched: use_state(|| false),
        update: use_state(Default::default),
    };
    use_hook(move || {
        reload_servers(state);
        crate::skin_page::load_skins(state);
        crate::update_view::start_checks(state);
        // old downloads nobody used for a month (at most once a day, after start-up)
        background(
            || {
                std::thread::sleep(std::time::Duration::from_secs(20));
                dl_core::assets::prune_cache(&boot().dirs)
            },
            |_| {},
        );
        // the start screen never waits longer than this
        let mut splash = state.splash;
        background(
            || std::thread::sleep(std::time::Duration::from_secs(SPLASH_MAX_SECS)),
            move |_| splash.set(false),
        );
    });
    // ...and ends sooner once there is something to show: the list (or why there is none),
    // and the chosen server's icon and first banner, from the last run or the web
    let start_ready = match &*state.servers.read() {
        ServerList::Loading => false,
        ServerList::Ready(_) => match state.chosen() {
            None => true,
            Some(server) => {
                let banner_ok = server.banners.is_empty()
                    || state.banners.read().get(&server.id).is_some_and(|s| !s.is_empty());
                let icon_ok = server.icon.is_none() || state.icons.read().contains_key(&server.id);
                (banner_ok && icon_ok) || *state.images_fetched.read()
            }
        },
        _ => true,
    };
    use_side_effect_with_deps(&start_ready, move |ready| {
        let mut splash = state.splash;
        if *ready && *splash.peek() {
            // a moment for the images to be decoded, so they are there as the screen lifts
            background(|| std::thread::sleep(std::time::Duration::from_millis(350)), move |_| splash.set(false));
        }
    });

    let window = Platform::get().current_window();
    let os_dark = *window.preferred_theme.read() == PreferredTheme::Dark;
    let dark = match state.settings.read().theme {
        ThemePreference::System => os_dark,
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
    };
    // the server list may set its own accent colour (MANIFEST_V1 §7.4), without rebuilding
    let accent = match &*state.servers.read() {
        ServerList::Ready(loaded) => loaded.distribution.branding.accent.filter(|c| Palette::accent_readable(dark, *c)),
        _ => None,
    };
    let palette_for = move |dark: bool, accent: Option<(u8, u8, u8)>| {
        let p = crate::palette::themed(dark);
        match accent {
            Some(c) => p.with_accent(c),
            None => p,
        }
    };
    let p = palette_for(dark, accent);
    let mut theme = use_init_theme(move || p.component_theme());
    use_side_effect_with_deps(&(dark, accent), move |(dark, accent)| {
        theme.set(palette_for(*dark, *accent).component_theme());
    });

    let page = *state.page.read();
    let reduce_motion = state.settings.read().reduce_motion;
    let chosen = state.chosen();
    let slides = chosen.as_ref().and_then(|s| state.banners.read().get(&s.id).cloned()).unwrap_or_default();
    let seconds = chosen.as_ref().map_or(dl_core::distribution::SLIDE_SECONDS, |s| s.slide_seconds);
    let playing = matches!(*state.play.read(), crate::play::PlayState::Started);
    // slideshow: one timer at a time, paused while a game runs (no work while playing)
    use_side_effect_with_deps(
        &(chosen.as_ref().map(|s| s.id.clone()), slides.len(), seconds, playing),
        move |(_, count, seconds, playing)| {
            let mut state = state;
            let next_gen = *state.slide_gen.peek() + 1;
            state.slide_gen.set(next_gen);
            if *count > 1 && !*playing {
                schedule_slide(state, next_gen, *seconds, *count);
            } else {
                state.slide.set(0);
            }
        },
    );
    let index = *state.slide.read();
    let banner = (!slides.is_empty()).then(|| slides[index % slides.len()].clone());

    rect()
        .width(Size::fill())
        .height(Size::fill())
        .background(p.bg)
        .color(p.text)
        .font_size(14.)
        // the chosen server's banner shows through on every page
        .child(home::backdrop(p, banner, reduce_motion, state.motion_allowed()))
        .child(home::scrim(p, page == Page::Home))
        .child(page_area(match page {
            Page::Home => home::Home {
                p,
                reduce_motion,
                state,
            }
            .into_element(),
            Page::Settings => pages::SettingsPage { p, state }.into_element(),
            Page::Skin => crate::skin_page::SkinPage { p, reduce_motion, state }.into_element(),
            Page::Account => pages::Account { p, reduce_motion, state }.into_element(),
        }))
        .child(TopBar {
            p,
            page: state.page,
            accounts: state.accounts,
            skins: state.skins,
            state,
        })
        .children((*state.picker_open.read()).then(|| home::ServerPicker { p, state }.into_element()))
        .children((*state.changes_open.read()).then(|| home::ChangesModal { p, state }.into_element()))
        .children(state.memory_warning.read().clone().map(|warning| crate::memory_view::MemoryModal { p, state, warning }.into_element()))
        .children(state.update.read().open.then(|| crate::update_view::UpdateModal { p, state }.into_element()))
        .child(crate::splash::Splash {
            p,
            visible: *state.splash.read(),
            reduce_motion,
        })
}

/// Where a page goes: over the backdrop and its scrim, below the top bar
fn page_area(content: Element) -> impl IntoElement {
    rect()
        .position(Position::new_absolute().top(0.).left(0.))
        .width(Size::fill())
        .height(Size::fill())
        .layer(3)
        .child(content)
}

#[derive(PartialEq)]
struct TopBar {
    p: Palette,
    page: State<Page>,
    accounts: State<dl_core::accounts::AccountList>,
    skins: State<HashMap<String, crate::skin::SkinPixels>>,
    state: AppState,
}

impl Component for TopBar {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let page = self.page;
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .layer(10)
            .width(Size::fill())
            .height(Size::px(TOP_BAR))
            .horizontal()
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .padding(Gaps::new(0., 8., 0., 28.))
            .window_drag()
            .child(
                rect()
                    .width(Size::flex(1.))
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .child(wordmark(p, 26.)),
            )
            .child(
                rect()
                    .horizontal()
                    .spacing(6.)
                    .children(Page::TABS.into_iter().map(move |target| Tab { p, target, page })),
            )
            .child(
                rect()
                    .width(Size::flex(1.))
                    .horizontal()
                    .main_align(Alignment::End)
                    .cross_align(Alignment::Center)
                    .spacing(6.)
                    .child(crate::update_view::VersionChip { p, state: self.state })
                    .child(AccountChip { p, page, accounts: self.accounts, skins: self.skins })
                    .child(rect().width(Size::px(10.)))
                    .child(window_button(TitlebarAction::Minimize, |w| w.set_minimized(true)))
                    .child(window_button(TitlebarAction::Maximize, |w| {
                        w.set_maximized(!w.is_maximized())
                    }))
                    .child(window_button(TitlebarAction::Close, |_| {})),
            )
    }
}

/// The top-left logo (`brand::LOGO_SVG`): text in the theme's text color, `#ACCENT` in the accent.
pub(crate) fn wordmark(p: Palette, height: f32) -> impl IntoElement {
    let svg = dl_core::brand::LOGO_SVG.replace("#ACCENT", &format!("#{:02X}{:02X}{:02X}", p.key.r(), p.key.g(), p.key.b()));
    let (w, h) = view_box(&svg).unwrap_or((6., 1.));
    SvgViewer::new(Bytes::from(svg))
        .color(p.text)
        .width(Size::px(height * w / h))
        .height(Size::px(height))
}

/// Width and height of an SVG's `viewBox`
fn view_box(svg: &str) -> Option<(f32, f32)> {
    let start = svg.find("viewBox=\"")? + "viewBox=\"".len();
    let end = start + svg[start..].find('"')?;
    let v: Vec<f32> = svg[start..end].split_whitespace().filter_map(|n| n.parse().ok()).collect();
    (v.len() == 4 && v[2] > 0. && v[3] > 0.).then(|| (v[2], v[3]))
}

fn window_button(action: TitlebarAction, apply: fn(&mut freya::winit::window::Window)) -> impl IntoElement {
    let close = matches!(action, TitlebarAction::Close);
    rect()
        .height(Size::px(36.))
        .corner_radius(8.)
        .overflow(Overflow::Clip)
        .child(TitlebarButton::new(action).on_press(move |_| {
            let platform = Platform::get();
            if close {
                platform.close_window(Platform::window_id());
            } else {
                platform.with_window(Platform::window_id(), apply);
            }
        }))
}

#[derive(PartialEq)]
struct Tab {
    p: Palette,
    target: Page,
    page: State<Page>,
}

impl Component for Tab {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let mut page = self.page;
        let target = self.target;
        let p = self.p;
        let active = *page.read() == target;
        let background = if active {
            p.glass_strong
        } else if *hover.read() {
            p.glass
        } else {
            Color::TRANSPARENT
        };
        rect()
            .padding(Gaps::new_symmetric(8., 18.))
            .corner_radius(10.)
            .background(background)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| page.set(target))
            .child(
                label()
                    .text(target.label())
                    .color(if active { p.text } else { p.muted })
                    .font_weight(if active {
                        FontWeight::SEMI_BOLD
                    } else {
                        FontWeight::NORMAL
                    }),
            )
    }
}

#[derive(PartialEq)]
struct AccountChip {
    p: Palette,
    page: State<Page>,
    accounts: State<dl_core::accounts::AccountList>,
    skins: State<HashMap<String, crate::skin::SkinPixels>>,
}

impl Component for AccountChip {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let mut page = self.page;
        let p = self.p;
        let active = *page.read() == Page::Account;
        let account = self.accounts.read().active_account().cloned();
        let skin = account.as_ref().and_then(|a| self.skins.read().get(&a.uuid).cloned());
        rect()
            .horizontal()
            .cross_align(Alignment::Center)
            .spacing(8.)
            .padding(Gaps::new(5., 14., 5., 6.))
            .corner_radius(99.)
            .background(if active || *hover.read() {
                p.glass_strong
            } else {
                p.glass
            })
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| page.set(Page::Account))
            .child(crate::skin::face(p, skin, 26.))
            .child(
                label()
                    .text(account.map_or_else(|| "로그인".to_owned(), |a| a.name))
                    .font_size(13.)
                    .color(p.text),
            )
    }
}

#[cfg(test)]
mod tests {
    use freya_testing::{TestingRunner, prelude::*};

    use super::*;

    fn settings_like_page() -> impl IntoElement {
        let p = crate::palette::themed(true);
        let rows = (0..20).map(|_| rect().width(Size::fill()).height(Size::px(60.)).background(p.surface).into_element());
        rect()
            .width(Size::fill())
            .height(Size::fill())
            .child(home::backdrop(p, None, true, false))
            .child(home::scrim(p, false))
            .child(page_area(
                crate::widgets::page(p, (1., 0.), "제목", None, rect().width(Size::fill()).spacing(10.).children(rows)).into_element(),
            ))
    }

    fn title_y(test: &TestingRunner) -> f32 {
        test.find(|node, element| Label::try_downcast(element).is_some_and(|l| l.text == "제목").then(|| node.layout().area.min_y()))
            .expect("the page title")
    }

    /// The fills over the backdrop lie above the page's scroll area (layers grow with nesting),
    /// so they must let the wheel through.
    #[test]
    fn the_wheel_scrolls_a_page_where_only_the_background_shows() {
        let mut test = launch_test(settings_like_page);
        test.sync_and_update();
        // on a row, in the margin beside the rows, and between two rows
        for cursor in [(250., 300.), (12., 300.), (488., 300.)] {
            let before = title_y(&test);
            test.scroll(cursor, (0., -50.));
            assert!(title_y(&test) < before, "nothing scrolled at {cursor:?}");
        }
    }
}
