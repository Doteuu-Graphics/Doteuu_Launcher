//! "Not enough game memory" window: Play stops here once, before anything is downloaded, when
//! the server asks for more memory than the game would get (MANIFEST_V1 §6.7). The player can
//! change the amount, or close it and press Play again to start anyway.

use dl_core::memory::{self, Shortage, Wanted};
use freya::prelude::*;

use crate::{
    app::{AppState, Page, update_settings},
    home::GlassButton,
    palette::Palette,
    widgets::{PrimaryButton, use_enter},
};

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryWarning {
    pub server_id: String,
    pub server_name: String,
    /// What the game would get (MiB)
    pub mb: u32,
    /// The player chose that amount in Settings
    pub chosen: bool,
    pub wanted: Wanted,
    pub shortage: Shortage,
}

impl MemoryWarning {
    /// What the game gets for this server, and what to tell about it
    pub fn check(server_id: &str, server_name: &str, chosen: Option<u32>, wanted: Option<Wanted>) -> (u32, Option<Self>) {
        let mb = memory::for_game(chosen, wanted, memory::pc_gb());
        let warning = memory::shortage(mb, wanted).zip(wanted).map(|(shortage, wanted)| Self {
            server_id: server_id.to_owned(),
            server_name: server_name.to_owned(),
            mb,
            chosen: chosen.is_some(),
            wanted,
            shortage,
        });
        (mb, warning)
    }

    /// The amounts it was about: other amounts are told again
    fn amounts(&self, mb: u32) -> String {
        format!("{mb}/{}/{}", self.wanted.minimum.unwrap_or(0), self.wanted.recommended.unwrap_or(0))
    }

    /// Told before: below the minimum once per run of the launcher, below the recommended
    /// amount once and for all
    pub fn told(&self, this_run: &[(String, String)], noted: &std::collections::BTreeMap<String, String>) -> bool {
        let amounts = self.amounts(self.mb);
        this_run.iter().any(|(id, told)| *id == self.server_id && *told == amounts)
            || (self.shortage == Shortage::BelowRecommended && noted.get(&self.server_id) == Some(&amounts))
    }

    /// Opens the window; the next Play starts the game
    pub fn open(self, mut state: AppState) {
        let amounts = self.amounts(self.mb);
        if self.shortage == Shortage::BelowRecommended {
            let (id, amounts) = (self.server_id.clone(), amounts.clone());
            update_settings(state.settings, state.problem, move |s| {
                s.memory_noted.insert(id, amounts);
            });
        }
        state.memory_told.write().push((self.server_id.clone(), amounts));
        state.memory_warning.set(Some(self));
    }
}

/// `최소 6GB · 권장 8GB`
pub fn wanted_text(wanted: Wanted) -> String {
    [(wanted.minimum, "최소"), (wanted.recommended, "권장")]
        .into_iter()
        .filter_map(|(mb, word)| mb.map(|mb| format!("{word} {}", memory::text(mb))))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(PartialEq)]
pub struct MemoryModal {
    pub p: Palette,
    pub state: AppState,
    pub warning: MemoryWarning,
}

impl Component for MemoryModal {
    fn render(&self) -> impl IntoElement {
        let p = self.p;
        let state = self.state;
        let w = &self.warning;
        let (opacity, offset) = use_enter(state.settings.read().reduce_motion);
        let mut warning = state.memory_warning;
        let mut told = state.memory_told;
        let mut page = state.page;
        let pc = memory::pc_gb();
        let automatic = memory::for_game(None, Some(w.wanted), pc);
        // more than now is possible by letting the launcher choose
        let fix = w.chosen && automatic > w.mb;
        // that amount is told here: no second window about it on the next Play
        let after_fix = (w.server_id.clone(), w.amounts(automatic));

        let (title, lead) = match (w.shortage, w.wanted.minimum, w.wanted.recommended) {
            (Shortage::BelowMinimum, Some(min), _) => (
                "게임 메모리가 부족해요",
                format!("이 서버는 게임 메모리가 {} 이상 있어야 해요. 지금대로 켜면 게임이 느려지거나 멈출 수 있어요.", memory::text(min)),
            ),
            (_, _, rec) => (
                "게임 메모리가 조금 적어요",
                format!("이 서버는 게임 메모리 {}를 권해요. 지금대로도 켤 수 있지만 게임이 끊길 수 있어요.", memory::text(rec.unwrap_or(w.mb))),
            ),
        };
        let advice = if fix {
            let enough = memory::shortage(automatic, Some(w.wanted)).is_none();
            let limit = if enough { "" } else { " 이 PC에서 안심하고 줄 수 있는 만큼이에요." };
            format!("\"자동으로 맞추기\"를 누르면 {}로 바꿔요.{limit}", memory::text(automatic))
        } else if w.chosen {
            "이 PC에서 더 올리면 PC 전체가 느려질 수 있어요. 다른 프로그램을 닫고 켜면 조금 나아요.".to_owned()
        } else {
            format!(
                "이 PC에서 게임에 안심하고 줄 수 있는 만큼({})만 써요. 다른 프로그램을 닫고 켜면 조금 나아요.",
                memory::text(w.mb)
            )
        };
        let fact = |name: &'static str, value: String| {
            rect()
                .width(Size::fill())
                .horizontal()
                .content(Content::Flex)
                .spacing(14.)
                .child(label().text(name).width(Size::px(84.)).font_size(13.).color(p.muted))
                .child(label().text(value).font_size(13.).color(p.text).width(Size::flex(1.)))
                .into_element()
        };
        let facts = rect()
            .width(Size::fill())
            .spacing(5.)
            .padding(Gaps::new_symmetric(12., 14.))
            .corner_radius(12.)
            .background(p.surface_2)
            .child(fact("지금", format!("{} ({})", memory::text(w.mb), if w.chosen { "직접 정함" } else { "자동" })))
            .child(fact("이 서버", wanted_text(w.wanted)))
            .children(pc.map(|gb| fact("이 PC", format!("{gb}GB"))));

        let mut buttons = rect()
            .width(Size::fill())
            .horizontal()
            .main_align(Alignment::End)
            .cross_align(Alignment::Center)
            .spacing(8.)
            .child(GlassButton {
                p,
                text: "메모리 설정",
                on_press: EventHandler::new(move |_| {
                    warning.set(None);
                    page.set(Page::Settings);
                }),
            });
        buttons = if fix {
            buttons
                .child(GlassButton { p, text: "닫기", on_press: EventHandler::new(move |_| warning.set(None)) })
                .child(PrimaryButton {
                    p,
                    text: "자동으로 맞추기",
                    enabled: true,
                    on_press: EventHandler::new(move |_| {
                        update_settings(state.settings, state.problem, |s| s.game_memory_auto = true);
                        told.write().push(after_fix.clone());
                        warning.set(None);
                    }),
                })
        } else {
            buttons.child(PrimaryButton { p, text: "확인", enabled: true, on_press: EventHandler::new(move |_| warning.set(None)) })
        };

        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            .width(Size::fill())
            .height(Size::fill())
            .layer(crate::app::LAYER_DIALOG)
            .background(p.bg.with_a(170))
            .main_align(Alignment::Center)
            .cross_align(Alignment::Center)
            .on_press(move |_| warning.set(None))
            .child(
                rect()
                    .width(Size::px(480.))
                    .corner_radius(22.)
                    .background(p.surface)
                    .padding(Gaps::new_all(22.))
                    .spacing(14.)
                    .opacity(opacity)
                    .offset_y(offset)
                    .on_press(|e: Event<PressEventData>| e.stop_propagation())
                    .child(
                        rect()
                            .width(Size::fill())
                            .spacing(3.)
                            .child(label().text(title).font_size(20.).font_weight(FontWeight::BOLD).color(p.text))
                            .child(label().text(w.server_name.clone()).font_size(12.5).color(p.muted).max_lines(1)),
                    )
                    .child(label().text(lead).font_size(14.).color(p.text).width(Size::fill()))
                    .child(facts)
                    .child(label().text(advice).font_size(13.).color(p.muted).width(Size::fill()))
                    .child(
                        label()
                            .text("그대로 하려면 창을 닫고 플레이를 한 번 더 눌러 주세요.")
                            .font_size(13.)
                            .color(p.key_text)
                            .width(Size::fill()),
                    )
                    .child(buttons),
            )
    }
}
