//! Start screen: the logo and a moving bar over the whole window while the server list and
//! the chosen server's icon and banner arrive (at most `app::SPLASH_MAX_SECS`), then it fades.

use freya::{animation::*, prelude::*};

use crate::palette::Palette;

/// Width of the loading bar and of the segment moving through it
const TRACK_WIDTH: f32 = 220.;
const SEGMENT_WIDTH: f32 = 72.;

#[derive(PartialEq)]
pub struct Splash {
    pub p: Palette,
    pub visible: bool,
    pub reduce_motion: bool,
}

impl Component for Splash {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let reduce = self.reduce_motion;
        let fade = use_animation_transition(if self.visible { 1. } else { 0. }, move |from: f32, to: f32| {
            AnimNum::new(from, to).time(if reduce { 1 } else { 450 }).ease(Ease::Out)
        });
        let opacity = fade.get().value();
        let gone = !self.visible && opacity <= 0.01;
        let sweep = use_animation(|conf| {
            conf.on_finish(OnFinish::restart());
            AnimNum::new(0., 1.).time(1200).ease(Ease::InOut)
        });
        // the bar moves only while the screen is up: no work once the launcher is shown
        use_side_effect_with_deps(&gone, move |gone| {
            let mut sweep = sweep;
            if *gone {
                sweep.reset();
            } else {
                sweep.start();
            }
        });
        if gone {
            return rect().into_element();
        }
        let x = sweep.get().value() * (TRACK_WIDTH + SEGMENT_WIDTH) - SEGMENT_WIDTH;
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(crate::app::LAYER_SPLASH)
            .opacity(opacity)
            .background(p.bg)
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .spacing(28.)
            .window_drag()
            .child(crate::app::wordmark(p, 44.))
            .child(
                rect()
                    .width(Size::px(TRACK_WIDTH))
                    .height(Size::px(4.))
                    .corner_radius(2.)
                    .overflow(Overflow::Clip)
                    .background(p.line)
                    .child(
                        rect()
                            .position(Position::new_absolute().top(0.).left(x))
                            .width(Size::px(SEGMENT_WIDTH))
                            .height(Size::fill())
                            .corner_radius(2.)
                            .background(p.key),
                    ),
            )
            .into_element()
    }
}
