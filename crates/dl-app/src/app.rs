//! Window root: theme, sidebar, the administrator's server list and the current page.

use dl_core::{
    Settings, ThemePreference,
    distribution::{self, Loaded, Source},
};
use freya::prelude::*;

use crate::{boot, pages, palette::Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Account,
    Settings,
}

impl Page {
    const MAIN: [Page; 1] = [Page::Home];
    const BOTTOM: [Page; 2] = [Page::Account, Page::Settings];

    fn label(self) -> &'static str {
        match self {
            Page::Home => "서버",
            Page::Account => "계정",
            Page::Settings => "설정",
        }
    }
}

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

/// Loads the server list on a background thread (network or disk), then updates the UI.
pub fn reload_servers(mut list: State<ServerList>) {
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
        let next = match rx.await {
            Ok(Ok(loaded)) => ServerList::Ready(Box::new(loaded)),
            Ok(Err(e)) => ServerList::Failed(e.to_string()),
            Err(_) => ServerList::Failed("loading stopped unexpectedly".into()),
        };
        list.set(next);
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
    use_hook(move || reload_servers(servers));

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

    rect()
        .width(Size::fill())
        .height(Size::fill())
        .horizontal()
        .content(Content::Flex)
        .background(p.bg)
        .color(p.text)
        .font_size(14.)
        .child(Sidebar { p, page })
        .child(
            rect().width(Size::flex(1.)).height(Size::fill()).child(match current {
                Page::Home => pages::Home {
                    p,
                    reduce_motion,
                    servers,
                    settings,
                    problem,
                }
                .into_element(),
                Page::Account => pages::Account { p, reduce_motion }.into_element(),
                Page::Settings => pages::SettingsPage { p, settings, problem }.into_element(),
            }),
        )
}

#[derive(PartialEq)]
struct Sidebar {
    p: Palette,
    page: State<Page>,
}

impl Component for Sidebar {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let page = self.page;
        rect()
            .width(Size::px(220.))
            .height(Size::fill())
            .background(p.sidebar)
            .padding(Gaps::new(22., 14., 18., 14.))
            .content(Content::Flex)
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::End)
                    .padding(Gaps::new(0., 10., 22., 10.))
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
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .spacing(4.)
                    .children(Page::MAIN.into_iter().map(move |target| NavItem { p, target, page })),
            )
            .child(
                rect()
                    .width(Size::fill())
                    .spacing(4.)
                    .children(Page::BOTTOM.into_iter().map(move |target| NavItem { p, target, page }))
                    .child(
                        label()
                            .text(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .font_size(11.5)
                            .color(p.muted)
                            .margin(Gaps::new(10., 0., 0., 12.)),
                    ),
            )
    }
}

#[derive(PartialEq)]
struct NavItem {
    p: Palette,
    target: Page,
    page: State<Page>,
}

impl Component for NavItem {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let mut page = self.page;
        let target = self.target;
        let p = self.p;
        let active = *page.read() == target;
        let background = if active {
            p.key_soft
        } else if *hover.read() {
            p.surface
        } else {
            p.sidebar
        };
        rect()
            .width(Size::fill())
            .padding(Gaps::new_symmetric(10., 12.))
            .corner_radius(10.)
            .background(background)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| page.set(target))
            .child(
                label()
                    .text(target.label())
                    .color(if active { p.key_text } else { p.text })
                    .font_weight(if active {
                        FontWeight::SEMI_BOLD
                    } else {
                        FontWeight::NORMAL
                    }),
            )
    }
}
