//! Window root: theme, sidebar and the current page.

use dl_core::{Settings, ThemePreference};
use freya::prelude::*;

use crate::{boot, pages, palette::Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Servers,
    Instances,
    Content,
    Account,
    Settings,
}

impl Page {
    const MAIN: [Page; 4] = [Page::Home, Page::Servers, Page::Instances, Page::Content];
    const BOTTOM: [Page; 2] = [Page::Account, Page::Settings];

    fn label(self) -> &'static str {
        match self {
            Page::Home => "홈",
            Page::Servers => "서버",
            Page::Instances => "인스턴스",
            Page::Content => "콘텐츠",
            Page::Account => "계정",
            Page::Settings => "설정",
        }
    }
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
                Page::Home => pages::Home { p, reduce_motion }.into_element(),
                Page::Settings => pages::SettingsPage { p, settings, problem }.into_element(),
                other => pages::Placeholder {
                    p,
                    reduce_motion,
                    page: other,
                }
                .into_element(),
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

pub(crate) use Page as AppPage;
