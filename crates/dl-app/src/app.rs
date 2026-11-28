//! Window root: theme, the top bar, the administrator's
//! server list with its banner images, and the current page.

use std::collections::HashMap;

use bytes::Bytes;
use dl_core::{
    Settings, ThemePreference, assets,
    distribution::{self, Loaded, Source},
};
use freya::prelude::*;

use crate::{boot, pages, palette::Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Settings,
    Account,
}

impl Page {
    const TABS: [Page; 2] = [Page::Home, Page::Settings];

    fn label(self) -> &'static str {
        match self {
            Page::Home => "서버",
            Page::Settings => "설정",
            Page::Account => "계정",
        }
    }
}

/// Height of the top bar; pages leave this much room at the top.
pub const TOP_BAR: f32 = 64.;

/// State of the server list (decision D-L5: it only comes from the administrator).
#[derive(Debug, Clone)]
pub enum ServerList {
    /// No distribution location was set for this launcher.
    NotConfigured,
    /// The location set by the administrator is not usable.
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

/// Banner images by server id, verified against the distribution's hashes.
pub type Banners = HashMap<String, Bytes>;

/// Loads the server list on a background thread, then its banner images.
pub fn reload_servers(mut list: State<ServerList>, mut banners: State<Banners>) {
    let source: Source = match &boot().source {
        Ok(Some(source)) => source.clone(),
        Ok(None) => return list.set(ServerList::NotConfigured),
        Err(e) => return list.set(ServerList::BadSource(e.to_string())),
    };
    list.set(ServerList::Loading);
    let (tx, rx) = futures_channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(distribution::load(&boot().dirs, &source));
    });
    spawn(async move {
        let loaded = match rx.await {
            Ok(Ok(loaded)) => loaded,
            Ok(Err(e)) => return list.set(ServerList::Failed(e.to_string())),
            Err(_) => return list.set(ServerList::Failed("loading stopped unexpectedly".into())),
        };
        let wanted: Vec<_> = loaded
            .distribution
            .servers
            .iter()
            .filter_map(|s| s.banner.clone().map(|b| (s.id.clone(), b)))
            .collect();
        list.set(ServerList::Ready(Box::new(loaded)));

        // Banners are decoration: failures only mean the gradient stays.
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let fetched: Banners = wanted
                .into_iter()
                .filter_map(|(id, reference)| {
                    assets::fetch_verified(&boot().dirs, &reference, assets::MAX_IMAGE_BYTES)
                        .ok()
                        .map(|bytes| (id, Bytes::from(bytes)))
                })
                .collect();
            let _ = tx.send(fetched);
        });
        if let Ok(fetched) = rx.await {
            banners.set(fetched);
        }
    });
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

pub fn app() -> impl IntoElement {
    let settings = use_state(|| boot().initial.clone());
    let problem = use_state(|| boot().problem.clone());
    let page = use_state(|| Page::Home);
    let servers = use_state(|| ServerList::Loading);
    let banners = use_state(Banners::new);
    use_hook(move || reload_servers(servers, banners));

    let window = Platform::get().current_window();
    let os_dark = *window.preferred_theme.read() == PreferredTheme::Dark;
    let dark = match settings.read().theme {
        ThemePreference::System => os_dark,
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
    };
    let p = if dark { Palette::dark() } else { Palette::light() };

    let mut theme = use_init_theme(move || p.component_theme());
    use_side_effect_with_deps(&dark, move |dark| {
        let p = if *dark { Palette::dark() } else { Palette::light() };
        theme.set(p.component_theme());
    });

    let current = *page.read();
    let reduce_motion = settings.read().reduce_motion;
    let brand = match &*servers.read() {
        ServerList::Ready(loaded) => loaded
            .distribution
            .branding
            .name
            .clone()
            .or_else(|| loaded.distribution.name.clone()),
        _ => None,
    };

    rect()
        .width(Size::fill())
        .height(Size::fill())
        .background(p.bg)
        .color(p.text)
        .font_size(14.)
        .child(match current {
            Page::Home => pages::Home {
                p,
                reduce_motion,
                servers,
                banners,
                settings,
                problem,
            }
            .into_element(),
            Page::Settings => pages::SettingsPage { p, settings, problem }.into_element(),
            Page::Account => pages::Account { p, reduce_motion }.into_element(),
        })
        .child(TopBar { p, page, brand })
}

#[derive(PartialEq)]
struct TopBar {
    p: Palette,
    page: State<Page>,
    brand: Option<String>,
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
            .padding(Gaps::new_symmetric(0., 28.))
            .child(
                rect()
                    .width(Size::flex(1.))
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(12.)
                    .child(
                        rect()
                            .horizontal()
                            .cross_align(Alignment::End)
                            .child(
                                label()
                                    .text("dot")
                                    .font_size(24.)
                                    .font_weight(FontWeight::BOLD)
                                    .color(p.text),
                            )
                            .child(
                                rect()
                                    .width(Size::px(7.))
                                    .height(Size::px(7.))
                                    .corner_radius(4.)
                                    .background(p.key)
                                    .margin(Gaps::new(0., 0., 6., 2.)),
                            ),
                    )
                    .children(self.brand.clone().map(|name| {
                        label()
                            .text(name)
                            .font_size(13.)
                            .color(p.muted)
                            .margin(Gaps::new(4., 0., 0., 0.))
                    })),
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
                    .child(AccountChip { p, page }),
            )
    }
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
}

impl Component for AccountChip {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let mut page = self.page;
        let p = self.p;
        let active = *page.read() == Page::Account;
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
            .child(
                rect()
                    .width(Size::px(26.))
                    .height(Size::px(26.))
                    .corner_radius(13.)
                    .background(p.key_soft),
            )
            .child(label().text("로그인").font_size(13.).color(p.text))
    }
}
