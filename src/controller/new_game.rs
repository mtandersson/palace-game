//! Options for the next deal, never mutations of the deal underneath.
use super::{seed, Input, Table};
use crate::layout::{self, PW};
use macroquad::prelude::Rect;
use palace::{DealSize, RuleSet};

pub(crate) const PICK_STANDARD: Rect = Rect::new(394., 230., 137., 44.);
pub(crate) const PICK_HOUSE: Rect = Rect::new(545., 230., 137., 44.);
const OPPONENT_SLOTS: [Rect; 4] =
    [Rect::new(394., 399., 90., 44.), Rect::new(492., 399., 90., 44.), Rect::new(590., 399., 90., 44.), Rect::new(688., 399., 96., 44.)];
pub(crate) const DEAL: Rect = Rect::new(616., 536., 168., 49.);
pub(crate) const CANCEL: Rect = Rect::new(216., 536., 129., 49.);

/// The menu's controls in the current layout.
pub(crate) struct Slots {
    pub standard: Rect,
    pub house: Rect,
    pub opponents: [Rect; 4],
    pub deal: Rect,
    pub cancel: Rect,
}

pub(crate) fn slots(house: bool, can_cancel: bool) -> Slots {
    let Some(p) = layout::portrait() else {
        return Slots { standard: PICK_STANDARD, house: PICK_HOUSE, opponents: OPPONENT_SLOTS, deal: DEAL, cancel: CANCEL };
    };
    let w = PW - 40.;
    let deal = p.primary(false);
    // Up to four opponents share the space above the buttons.
    let top = if house { 262. } else { 180. };
    let step = ((deal.y - 10. - top) / 4.).min(70.);
    let cancel = if can_cancel { Rect::new(20., deal.y, 110., deal.h) } else { Rect::new(-PW, deal.y, 0., 0.) };
    let left = if can_cancel { 140. } else { 20. };
    Slots {
        standard: Rect::new(20., 94., (w - 8.) / 2., 50.),
        house: Rect::new(20. + (w + 8.) / 2., 94., (w - 8.) / 2., 50.),
        opponents: [0., 1., 2., 3.].map(|i| Rect::new(20., top + i * step, w, step - 8.)),
        deal: Rect::new(left, deal.y, PW - 20. - left, deal.h),
        cancel,
    }
}

pub(crate) fn size_rect(size: DealSize) -> Rect {
    if layout::portrait().is_some() {
        return Rect::new(20. + (size.get() - 1) as f32 * 44., 178., 41., 48.);
    }
    Rect::new(394. + (size.get() - 1) as f32 * 46., 315., 41., 40.)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Difficulty {
    #[default]
    Easy,
    Medium,
    Hard,
    /// The reinforcement-learned policy (needs exported weights).
    Neural,
}

impl Difficulty {
    /// Menu and in-game names. Keep the underlying policy when switching rules.
    pub(crate) fn labels(self, house: bool) -> (&'static str, &'static str) {
        match self {
            Self::Easy => ("Easy", "EASY OPPONENT"),
            Self::Medium => ("Medium", "MEDIUM OPPONENT"),
            Self::Neural if house => ("Neural", "NEURAL OPPONENT"),
            Self::Hard | Self::Neural => ("Hard", "HARD OPPONENT"),
        }
    }

    /// Exported weights for the Neural opponent were found (checked once).
    pub(crate) fn neural_available() -> bool {
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *AVAILABLE.get_or_init(palace::neural_bot::NeuralBot::available)
    }

    pub(crate) fn advanced_available(rules: RuleSet, house_size: DealSize) -> bool {
        palace::hard_bot::hard_available(rules, house_size)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NewGame {
    pub(crate) rules: RuleSet,
    pub(crate) house_size: DealSize,
    pub(crate) difficulty: Difficulty,
    pub(crate) can_cancel: bool,
}

impl NewGame {
    pub(crate) fn advanced_available(self) -> bool {
        Difficulty::advanced_available(self.rules, self.house_size)
    }

    pub(crate) fn neural_available(self) -> bool {
        if self.rules == RuleSet::Standard {
            static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *AVAILABLE.get_or_init(|| palace::neural_bot::NeuralBot::standard(0).is_some())
        } else {
            self.advanced_available() && Difficulty::neural_available()
        }
    }

    /// Filter before assigning slots so the remaining buttons stay together.
    pub(crate) fn opponent_buttons(self) -> impl Iterator<Item = (Difficulty, Rect)> {
        use Difficulty::*;
        [Easy, Medium, Hard, Neural]
            .into_iter()
            .filter(move |level| match level {
                Easy => true,
                Medium => self.rules == RuleSet::Standard || self.advanced_available(),
                Hard => self.advanced_available(),
                Neural => self.neural_available(),
            })
            .zip(slots(self.rules == RuleSet::House, self.can_cancel).opponents)
    }

    fn check_difficulty(&mut self) {
        if !self.opponent_buttons().any(|(level, _)| level == self.difficulty) {
            self.difficulty = Difficulty::Easy;
        }
    }
}

impl Table {
    /// The native entry point presents choices before exposing any deal.
    pub(crate) fn at_launch(now: f64, reduced_motion: bool) -> Self {
        let mut t = Self::new(now, reduced_motion);
        t.open_new_game(false);
        t
    }

    pub(super) fn open_new_game(&mut self, can_cancel: bool) {
        let mut config = NewGame { rules: self.game.rules(), house_size: self.house_deal_size, difficulty: self.opponent, can_cancel };
        config.check_difficulty();
        self.stop_finish();
        self.new_game = Some(config);
        // A gesture begun before opening the menu cannot continue beneath it.
        self.grab = None;
        self.play_grab = None;
        self.sheet = None;
        self.picked_open = None;
    }

    pub(super) fn new_game_input(&mut self, keys: &Input, now: f64) {
        let Some(mut config) = self.new_game else { return };
        let slots = slots(config.rules == RuleSet::House, config.can_cancel);
        let clicked = |rect: Rect| keys.click && rect.contains(keys.pointer);
        if config.can_cancel && (keys.cancel || clicked(slots.cancel)) {
            self.new_game = None;
            return;
        }

        if clicked(slots.standard) {
            config.rules = RuleSet::Standard;
        } else if clicked(slots.house) {
            config.rules = RuleSet::House;
        } else if let Some((level, _)) = config.opponent_buttons().find(|(_, rect)| clicked(*rect)) {
            config.difficulty = level;
        } else if config.rules == RuleSet::House {
            if let Some(size) = DealSize::ALL.into_iter().find(|&n| clicked(size_rect(n))) {
                config.house_size = size;
            }
        }
        config.check_difficulty();

        if keys.confirm || clicked(slots.deal) {
            let mut next = Self::from_seed_with_opponent(
                now,
                self.motion_settings.reduced,
                config.rules,
                config.house_size,
                seed(),
                config.difficulty,
            );
            next.counting = self.counting;
            // A stopped native decision can still be returning from its
            // bounded compute. Retain the old receiver/session across deals,
            // so a new takeover cannot start another worker until it returns.
            next.finish = std::mem::take(&mut self.finish);
            *self = next;
        } else {
            self.new_game = Some(config);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{COUNTING, PLAY, RESTART};
    use macroquad::prelude::{vec2, Vec2};

    fn click(t: &mut Table, rect: Rect, at: f64) {
        t.step(Input { pointer: vec2(rect.x + 5., rect.y + 5.), click: true, ..Input::default() }, at);
    }

    #[test]
    fn native_launch_waits_for_deal_and_hard_is_selected_only_before_dealing() {
        let mut t = Table::at_launch(0., true);
        let frame = t.frame(Vec2::ZERO, 1.);
        assert_eq!(frame.new_game.unwrap().difficulty, Difficulty::Easy);
        assert!(!frame.controls.can_interact && !frame.controls.play.enabled);
        t.step(Input { cancel: true, ..Input::default() }, 1.);
        click(&mut t, PLAY, 1.); // clicks on the covered table do not start play
        click(&mut t, OPPONENT_SLOTS[3], 1.);
        assert_eq!(t.new_game.unwrap().difficulty, Difficulty::Easy);
        assert!(!t.new_game.unwrap().opponent_buttons().any(|(level, _)| level == Difficulty::Hard));
        click(&mut t, PICK_HOUSE, 1.);
        click(&mut t, size_rect(DealSize::new(4).unwrap()), 1.);
        click(&mut t, OPPONENT_SLOTS[2], 1.);
        assert_eq!(t.new_game.unwrap().difficulty, Difficulty::Hard);
        assert_eq!(t.game.rules(), RuleSet::Standard); // not applied to the covered deal
        click(&mut t, DEAL, 2.);
        assert!(t.new_game.is_none() && t.game.setup);
        assert_eq!(t.game.rules(), RuleSet::House);
        assert_eq!(t.game.deal_size(), DealSize::new(4).unwrap());
        let hard = t.frame(Vec2::ZERO, 2.);
        assert_eq!(hard.opponent, Difficulty::Hard);
        assert!(!hard.can_set_rules);
        drop(hard);
        click(&mut t, crate::STANDARD, 2.1);
        assert_eq!(t.game.rules(), RuleSet::House);
        assert_eq!(t.game.deal_size(), DealSize::new(4).unwrap());
        assert_eq!(t.opponent, Difficulty::Hard);
    }

    #[test]
    fn unsupported_hard_is_visibly_easy_and_counting_stays_independent() {
        let mut t = Table::new(0., true);
        click(&mut t, COUNTING, 1.);
        assert!(t.counting);
        click(&mut t, RESTART, 2.);
        click(&mut t, PICK_HOUSE, 2.);
        click(&mut t, OPPONENT_SLOTS[2], 2.);
        assert_eq!(t.new_game.unwrap().difficulty, Difficulty::Hard);
        click(&mut t, size_rect(DealSize::new(5).unwrap()), 2.);
        click(&mut t, OPPONENT_SLOTS[2], 2.);
        click(&mut t, OPPONENT_SLOTS[1], 2.);
        let config = t.frame(Vec2::ZERO, 2.).new_game.unwrap();
        assert!(!config.advanced_available());
        assert_eq!(config.difficulty, Difficulty::Easy);
        t.step(Input { confirm: true, ..Input::default() }, 3.);
        assert_eq!(t.opponent, Difficulty::Easy);
        assert_eq!(t.game.deal_size(), DealSize::new(5).unwrap());
        assert!(t.counting);
    }

    #[test]
    fn medium_is_selectable_and_keeps_its_label_after_dealing_and_reopening() {
        let mut t = Table::at_launch(0., true);
        click(&mut t, PICK_HOUSE, 1.);
        click(&mut t, OPPONENT_SLOTS[1], 1.);
        assert_eq!(t.new_game.unwrap().difficulty, Difficulty::Medium);
        click(&mut t, DEAL, 2.);
        assert_eq!(t.frame(Vec2::ZERO, 2.).opponent, Difficulty::Medium);
        assert!(t.hard_setup.is_some());
        click(&mut t, RESTART, 3.);
        assert_eq!(t.new_game.unwrap().difficulty, Difficulty::Medium);
    }

    #[test]
    fn switching_rules_compacts_the_opponents_and_clears_unavailable_choices() {
        use Difficulty::*;
        let mut t = Table::at_launch(0., true);
        let levels = |t: &Table| t.new_game.unwrap().opponent_buttons().map(|(level, _)| level).collect::<Vec<_>>();
        let mut standard = vec![Easy, Medium];
        if t.new_game.unwrap().neural_available() {
            standard.push(Neural);
        }
        assert_eq!(levels(&t), standard);
        click(&mut t, PICK_HOUSE, 1.);
        let mut full = vec![Easy, Medium, Hard];
        if t.new_game.unwrap().neural_available() {
            full.push(Neural);
        }
        for size in DealSize::ALL {
            click(&mut t, size_rect(size), 2.);
            if matches!(size.get(), 3 | 4) {
                assert_eq!(levels(&t), full);
            } else {
                assert_eq!(levels(&t), [Easy]);
            }
        }
        click(&mut t, size_rect(DealSize::STANDARD), 3.);
        click(&mut t, OPPONENT_SLOTS[1], 4.);
        assert_eq!(t.new_game.unwrap().difficulty, Medium);
        click(&mut t, PICK_STANDARD, 5.);
        assert_eq!(levels(&t), standard);
        assert_eq!(t.new_game.unwrap().difficulty, Medium);
        click(&mut t, OPPONENT_SLOTS[standard.len() - 1], 6.);
        assert_eq!(t.new_game.unwrap().difficulty, *standard.last().unwrap());
        click(&mut t, PICK_HOUSE, 7.);
        assert_eq!(t.new_game.unwrap().difficulty, if full.contains(standard.last().unwrap()) { *standard.last().unwrap() } else { Easy });
        click(&mut t, size_rect(DealSize::new(5).unwrap()), 8.);
        assert_eq!(t.new_game.unwrap().difficulty, Easy);
    }

    #[test]
    fn only_standard_displays_the_neural_policy_as_hard() {
        assert_eq!(Difficulty::Neural.labels(false), ("Hard", "HARD OPPONENT"));
        assert_eq!(Difficulty::Neural.labels(true), ("Neural", "NEURAL OPPONENT"));
        assert_eq!(Difficulty::Hard.labels(true), ("Hard", "HARD OPPONENT"));
    }

    #[test]
    fn standard_medium_uses_the_regular_standard_opening() {
        let mut t = Table::at_launch(0., true);
        click(&mut t, OPPONENT_SLOTS[1], 1.);
        click(&mut t, DEAL, 2.);
        assert_eq!(t.opponent, Difficulty::Medium);
        assert!(t.bot.is_some() && t.hard_setup.is_none());
        assert_eq!(t.game.rules(), RuleSet::Standard);
    }

    #[test]
    fn standard_neural_uses_standard_setup_when_available() {
        let mut t = Table::at_launch(0., true);
        let available = t.new_game.unwrap().neural_available();
        click(&mut t, OPPONENT_SLOTS[2], 1.);
        click(&mut t, DEAL, 2.);
        assert_eq!(t.bot.is_some(), available);
        assert!(t.hard_setup.is_none());
        assert_eq!(t.opponent, if available { Difficulty::Neural } else { Difficulty::Easy });
    }

    #[test]
    fn cancel_new_game_without_touching_live_play_or_settings() {
        let mut t = Table::from_seed(0., true, RuleSet::Standard, DealSize::STANDARD, 9);
        t.start(1.);
        let before = t.game.observation();
        click(&mut t, RESTART, 2.);
        click(&mut t, PICK_HOUSE, 3.);
        click(&mut t, OPPONENT_SLOTS[2], 3.);
        click(&mut t, COUNTING, 4.);
        click(&mut t, PLAY, 4.);
        t.step(Input { pickup: true, right_click: true, ..Input::default() }, 5.);
        assert_eq!(t.game.observation(), before);
        click(&mut t, CANCEL, 6.);
        assert!(t.new_game.is_none());
        assert!(!t.counting);
        assert_eq!(t.game.observation(), before);
        assert_eq!(t.opponent, Difficulty::Easy);
    }
}
