//! Small shared pieces: enter transition, buttons, cards, setting rows.

use freya::{animation::*, prelude::*};

use crate::palette::Palette;

/// Fade + slide-up when a screen appears. Event-driven only (L0 rule), and
/// instant when the user asked for reduced motion.
pub fn use_enter(reduce_motion: bool) -> (f32, f32) {
    let anim = use_animation(move |conf| {
        conf.on_creation(OnCreation::Run);
        let (fade, slide) = if reduce_motion { (1, 1) } else { (180, 220) };
        (
            AnimNum::new(0., 1.).time(fade).ease(Ease::Out),
            AnimNum::new(12., 0.).time(slide).ease(Ease::Out),
        )
    });
    anim.get().value()
}

/// A page with a title, an optional description and its content, animated in.
pub fn page(
    p: Palette,
    enter: (f32, f32),
    title: &'static str,
    description: Option<&'static str>,
    body: impl IntoElement,
) -> impl IntoElement {
    let (opacity, offset) = enter;
    let view = ScrollView::new().width(Size::fill()).height(Size::fill()).child(
        rect()
            .width(Size::fill())
            .padding(Gaps::new(8., 44., 32., 44.))
            .spacing(20.)
            .opacity(opacity)
            .offset_y(offset)
            .child(
                rect()
                    .spacing(6.)
                    .child(
                        label()
                            .text(title)
                            .font_size(28.)
                            .font_weight(FontWeight::BOLD)
                            .color(p.text),
                    )
                    .children(description.map(|d| label().text(d).color(p.muted))),
            )
            .child(body),
    );
    // the page ends below the top bar, so what scrolls up does not run through the logo
    rect()
        .width(Size::fill())
        .height(Size::fill())
        .padding(Gaps::new(crate::app::TOP_BAR, 0., 0., 0.))
        .child(view)
}

pub fn card(p: Palette) -> Rect {
    rect()
        .width(Size::fill())
        .corner_radius(18.)
        .background(p.surface)
        .padding(Gaps::new_all(22.))
        .spacing(10.)
}

pub fn section_title(p: Palette, text: &'static str) -> impl IntoElement {
    label()
        .text(text)
        .font_size(13.)
        .font_weight(FontWeight::SEMI_BOLD)
        .color(p.muted)
        .margin(Gaps::new(14., 0., 2., 2.))
}

pub fn chip(p: Palette, text: impl Into<String>, key: bool) -> impl IntoElement {
    rect()
        .padding(Gaps::new_symmetric(3., 10.))
        .corner_radius(99.)
        .background(if key { p.key_soft } else { p.line })
        .child(
            label()
                .text(text.into())
                .font_size(12.5)
                .max_lines(1)
                .color(if key { p.key_text } else { p.muted }),
        )
}

/// One row in Settings: text on the left, control on the right.
pub fn setting_row(
    p: Palette,
    title: &'static str,
    description: impl Into<std::borrow::Cow<'static, str>>,
    control: impl IntoElement,
) -> impl IntoElement {
    let description = description.into();
    rect()
        .width(Size::fill())
        .horizontal()
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(16.)
        .corner_radius(14.)
        .background(p.surface)
        .min_height(Size::px(58.))
        .padding(Gaps::new_symmetric(12., 18.))
        .child(
            rect()
                .width(Size::flex(1.))
                .spacing(2.)
                .child(label().text(title).font_weight(FontWeight::SEMI_BOLD).color(p.text))
                .children((!description.is_empty()).then(|| label().text(description).font_size(12.5).color(p.muted))),
        )
        .child(control)
}

#[derive(PartialEq)]
pub struct PrimaryButton {
    pub p: Palette,
    pub text: &'static str,
    pub enabled: bool,
    pub on_press: EventHandler<()>,
}

impl Component for PrimaryButton {
    fn render(&self) -> impl IntoElement {
        let mut hover = use_state(|| false);
        let on_press = self.on_press.clone();
        let enabled = self.enabled;
        let p = self.p;
        let background = if !enabled {
            p.surface_2
        } else if *hover.read() {
            p.key_hover
        } else {
            p.key
        };
        rect()
            .padding(Gaps::new_symmetric(10., 20.))
            .corner_radius(12.)
            .background(background)
            .on_pointer_enter(move |_| hover.set(true))
            .on_pointer_leave(move |_| hover.set(false))
            .on_press(move |_| {
                if enabled {
                    on_press.call(())
                }
            })
            .child(
                label()
                    .text(self.text)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .color(if enabled { p.on_key } else { p.muted }),
            )
    }
}

/// One line for the server list address (D-L13): the official launcher works with any server
/// without rebuilding. Shown only when the administrator fixed no address.
#[derive(PartialEq)]
pub struct DistributionField {
    pub p: Palette,
    pub state: crate::app::AppState,
}

impl Component for DistributionField {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let saved = state.settings.read().distribution.clone().unwrap_or_default();
        let value = use_state(move || saved);
        let mut error = use_state(|| None::<&'static str>);
        let mut apply = move |text: String| {
            let text = text.trim().to_owned();
            let next = if text.is_empty() {
                None
            } else if dl_core::distribution::player_source(&text).is_ok() {
                Some(text)
            } else {
                error.set(Some("https://로 시작하는 주소를 넣어 주세요."));
                return;
            };
            error.set(None);
            crate::app::update_settings(state.settings, state.problem, |s| s.distribution = next);
            crate::app::reload_servers(state);
        };
        card(p)
            .spacing(10.)
            .child(label().text("서버 관리자에게 받은 주소를 넣어 주세요").font_weight(FontWeight::SEMI_BOLD).color(p.text))
            .child(
                // Content::Flex: the field takes what is left, the button keeps its size
                rect()
                    .width(Size::fill())
                    .horizontal()
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .spacing(10.)
                    .child(
                        Input::new(value)
                            .placeholder("https://example.github.io/dot-dist/distribution.json")
                            .width(Size::flex(1.))
                            .on_submit(move |text: String| apply(text)),
                    )
                    .child(PrimaryButton { p, text: "불러오기", enabled: true, on_press: EventHandler::new(move |_| apply(value.read().clone())) }),
            )
            .children((*error.read()).map(|m| label().text(m).font_size(12.5).color(p.danger)))
    }
}
