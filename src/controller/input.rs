//! Controller input layer: the same predicates drive hit testing and paint.
use super::{RuleSet, Table, Zone};
use crate::{AUTO_DRAW, CLOSE, COUNTING, HELP, HOUSE, PLAY, RESTART, STANDARD, TAKE};
use macroquad::prelude::Vec2;

#[derive(Default)]
pub(crate) struct Input {
    pub pointer: Vec2,
    pub click: bool,
    pub right_click: bool,
    pub down: bool,
    pub release: bool,
    pub shift: bool,
    pub cancel: bool,
    pub help: bool,
    pub motion: bool,
    pub confirm: bool,
    pub pickup: bool,
    pub left: bool,
    pub right: bool,
    pub mark: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Button {
    pub label: &'static str,
    pub enabled: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Controls {
    pub can_interact: bool,
    pub mine: bool,
    pub play: Button,
    pub take: Option<Button>,
    pub standard_draw: Option<Button>,
    pub stock: bool,
}

impl Table {
    pub(super) fn controls(&self, now: f64) -> Controls {
        let t = self;
        if t.new_game.is_some() {
            return Controls {
                can_interact: false,
                mine: false,
                play: Button { label: "Deal cards", enabled: false },
                take: None,
                standard_draw: None,
                stock: false,
            };
        }
        let house = t.game.rules() == RuleSet::House;
        let unlocked = !t.help && !t.in_motion(now);
        let resolving = !t.game.setup && t.in_motion(now);
        let mine = t.game.setup || (unlocked && !t.game.is_finished() && t.game.turn == 0);
        let passing = mine && t.game.can_pass();
        let hidden_turn = t.game.zone() == Zone::Hidden;
        let can_interact = mine && unlocked;
        let input = can_interact && t.drag().is_none() && t.play_drag().is_none();
        let stock = input && t.can_gamble();
        let selection_ok = !t.selected.is_empty() && t.game.selected_top(&t.selected).is_some();
        let run = !t.selected.is_empty() && t.game.can_mark_run(&t.selected);
        let play_text = if resolving {
            "Playing…"
        } else if t.game.setup {
            "Start game"
        } else if passing {
            "Pass"
        } else if hidden_turn {
            "Reveal card"
        } else if t.selected.is_empty() && stock {
            "Draw blind"
        } else if run && !selection_ok {
            "Add to run"
        } else if run && t.selected.len() >= 3 {
            "Play straight"
        } else {
            "Play selected"
        };
        let playable = input
            && (!t.game.setup || t.game.setup_ready())
            && (t.game.setup || passing || hidden_turn || selection_ok || (t.selected.is_empty() && stock));
        let take = if !t.game.setup {
            Some(Button { label: "Pick up pile", enabled: input && t.game.can_pickup() })
        } else if house {
            Some(Button { label: "Auto draw", enabled: input })
        } else {
            Some(Button { label: if t.stacking { "Mode: stack" } else { "Mode: swap" }, enabled: input && t.can_change_mode() })
        };
        let standard_draw = (t.game.setup && !house).then_some(Button { label: "Auto draw", enabled: input });
        Controls { can_interact, mine, stock, standard_draw, play: Button { label: play_text, enabled: playable }, take }
    }

    pub(crate) fn step(&mut self, keys: Input, now: f64) {
        let t = self;
        let (m, click, right_click) = (keys.pointer, keys.click, keys.right_click);
        if t.new_game.is_some() {
            t.new_game_input(&keys, now);
            return;
        }
        if !t.help && click && RESTART.contains(m) {
            t.open_new_game(true);
            return;
        }
        if click || right_click {
            t.keyboard_nav = false;
        }

        t.advance_motion(now);
        let cancel_play = (right_click || keys.cancel) && t.play_grab.take().is_some();
        if click || keys.help || keys.motion || keys.confirm || keys.pickup || keys.mark {
            t.play_grab = None;
        }
        if click || right_click || keys.cancel || keys.help || keys.motion || keys.confirm {
            t.grab = None;
        }
        if keys.motion {
            t.reduced_motion = !t.reduced_motion;
            t.deal_began = now - 1.;
            t.bot_prep_skipped = true;
            t.flight = None;
            t.setup_swap = None;
            t.setup_returns.clear();
            t.setup_open_moves.clear();
            t.pile_clear = None;
            t.refills.clear();
            if t.reduced_motion {
                t.advance_auto_draw(now);
            }
            t.message = if t.reduced_motion && t.game.setup {
                super::bot_setup::summary(&t.game, t.hard_setup.as_ref()).unwrap_or_else(|| "Reduced motion is on.".into())
            } else if t.reduced_motion {
                "Reduced motion is on.".into()
            } else {
                "Animations are on.".into()
            };
        }
        if keys.help || (!t.help && click && HELP.contains(m)) {
            t.help = !t.help;
        } else if t.help && (keys.cancel || (click && CLOSE.contains(m))) {
            t.help = false;
        } else if !t.help && click && COUNTING.contains(m) {
            t.counting = !t.counting;
        } else if !t.help && t.can_change_rules() && click && (STANDARD.contains(m) || HOUSE.contains(m)) {
            let rules = if HOUSE.contains(m) { RuleSet::House } else { RuleSet::Standard };
            t.choose_rules(rules, now);
        } else if t.controls(now).can_interact {
            if keys.cancel && !cancel_play {
                t.selected.clear();
            }
            let zone = t.game.zone();
            let controls = t.controls(now);
            // Enter also explains a partial straight, unlike a disabled button.
            if keys.confirm || (click && PLAY.contains(m) && controls.play.enabled) {
                t.play(None, now);
            } else if click && AUTO_DRAW.contains(m) && controls.standard_draw.is_some_and(|b| b.enabled) {
                t.auto_draw(now);
            } else if controls.take.is_some_and(|button| button.enabled) && ((click && TAKE.contains(m)) || (!t.game.setup && keys.pickup))
            {
                if !t.game.setup {
                    t.pickup(now);
                } else if t.game.rules() == RuleSet::House {
                    t.auto_draw(now);
                } else {
                    t.stacking = !t.stacking;
                    t.selected.clear();
                    t.message = if t.stacking {
                        "Drag a hand card onto any matching face-up card."
                    } else {
                        "Drag a hand card onto one of your face-up cards."
                    }
                    .into();
                }
            } else if t.game.setup {
                t.setup_pointer(m, click, keys.down, keys.release, now);
            } else {
                let order = t.display_order(0, zone);
                if !order.is_empty() && keys.right {
                    t.keyboard_nav = true;
                    t.focus = (t.focus + 1) % order.len();
                }
                if !order.is_empty() && keys.left {
                    t.keyboard_nav = true;
                    t.focus = (t.focus + order.len() - 1) % order.len();
                }
                if cancel_play {
                    // Esc or right-click cancels the gesture without changing marks.
                } else if right_click || (click && zone != Zone::Hidden && keys.shift) {
                    t.click_in_play(m, true, now);
                } else if keys.mark && !order.is_empty() {
                    let i = order[t.focus.min(order.len() - 1)];
                    if matches!(zone, Zone::Hidden) {
                        t.play(Some(i), now);
                    } else {
                        t.choose(i);
                    }
                } else {
                    t.play_pointer(m, click, keys.down, keys.release, now);
                }
            }
        } else {
            t.play_grab = None;
        }

        t.update_bot(now);
        t.update_outcome(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PILE, STOCK};
    use macroquad::prelude::vec2;
    use palace::bot::{Action, Bot, Observation};
    use palace::{Card, Game, Rank, Suit};

    struct Fixed(Action);
    impl Bot for Fixed {
        fn choose(&mut self, _: &Observation) -> Option<Action> {
            Some(self.0.clone())
        }
    }

    fn house() -> Table {
        let mut t = Table::new(0., false);
        t.game = Game::new(261);
        assert!(t.game.set_rules(RuleSet::House));
        t
    }

    #[test]
    fn house_row_sizes_come_from_new_game_only_and_redeal_every_row() {
        use crate::controller::new_game::{size_rect, DEAL, PICK_HOUSE};
        use palace::DealSize;
        let at = |r: macroquad::prelude::Rect| vec2(r.x + 5., r.y + 5.);
        let click = |t: &mut Table, r, now| t.step(Input { pointer: at(r), click: true, ..Input::default() }, now);
        let mut t = house();
        t.counting = true;
        let eight = DealSize::new(8).unwrap();

        // The table itself offers no row-size picker; clicking its old spot does nothing.
        click(&mut t, macroquad::prelude::Rect::new(628. + 7. * 39., 348., 34., 33.), 0.5);
        assert_eq!(t.game.deal_size(), DealSize::STANDARD);

        click(&mut t, RESTART, 1.);
        click(&mut t, PICK_HOUSE, 1.);
        click(&mut t, size_rect(eight), 1.);
        click(&mut t, DEAL, 1.);
        assert_eq!(t.game.deal_size(), eight);
        assert_eq!(t.game.stock.len(), 4);
        assert!(t.counting && t.game.pile.is_empty());
        let in_flight = t.frame(Vec2::ZERO, 1.65);
        assert_eq!(in_flight.cards.len() + in_flight.flights.len(), 48);
        assert!(!in_flight.flights.is_empty() && !in_flight.controls.play.enabled);
        let settled = t.frame(Vec2::ZERO, t.bot_prep_end() + 0.01);
        assert_eq!(settled.cards.len(), 48);
        assert!(settled.flights.is_empty() && settled.controls.play.enabled);
        for who in 0..2 {
            assert_eq!(t.board_row(who, false).len(), 8);
            assert_eq!(t.board_row(who, true).len(), 8);
            assert_eq!(t.hand_row(who).len(), 8);
            let row = t.board_row(who, false);
            assert!(row.windows(2).all(|p| p[1].x - p[0].x >= crate::CW));
        }

        // Standard always deals three; House returns to the chosen size.
        click(&mut t, STANDARD, 3.);
        assert_eq!(t.frame(Vec2::ZERO, t.bot_prep_end() + 0.01).cards.len(), 18);
        assert_eq!(t.game.stock.len(), 34);
        click(&mut t, HOUSE, 4.);
        assert_eq!(t.frame(Vec2::ZERO, t.bot_prep_end() + 0.01).cards.len(), 48);
    }

    #[test]
    fn stock_and_pickup_follow_the_verified_action_not_play_availability() {
        for action in [Action::Gamble, Action::PickUp] {
            let mut t = house();
            t.game.setup = false;
            t.game.turn = 1;
            t.game.pile.push(Card::new(Rank::Six, Suit::Hearts));
            t.game.players[1].hand = Suit::ALL[..3].iter().map(|&suit| Card::new(Rank::Eight, suit)).collect();
            t.game.stock = vec![Card::new(Rank::Nine, Suit::Spades)];
            assert!(t.game.can_play(0) && t.game.can_pickup() && t.game.can_gamble());
            let mut fixed = Fixed(action.clone());
            t.apply_bot_turn(1., |game| game.bot_turn_with(&mut fixed));
            let f = t.flight.as_ref().unwrap();
            if action == Action::Gamble {
                assert_eq!((f.from, f.to, f.flip), (STOCK, PILE, true));
                let frame = t.frame(STOCK, 1.01);
                assert_eq!(frame.flights[0].face, None);
                assert_eq!(frame.message, "Revealing a card…");
                assert_eq!(frame.pile, (1, Some(Card::new(Rank::Six, Suit::Hearts))));
                assert_eq!(t.frame(STOCK, 1.2).flights[0].face, Some(Card::new(Rank::Nine, Suit::Spades)));
            } else {
                assert_eq!((f.from, f.flip), (PILE, false));
                assert_ne!(f.to, STOCK);
                assert_eq!(t.game.stock.len(), 1);
            }
            assert!(t.refills.is_empty());
        }
    }

    #[test]
    fn preflip_frame_cannot_signal_if_a_bot_gamble_will_fail() {
        let play = |rank| {
            let mut t = house();
            t.counting = true;
            t.game.setup = false;
            t.game.turn = 1;
            t.game.pile.push(Card::new(Rank::Six, Suit::Hearts));
            t.game.stock = vec![Card::new(rank, Suit::Spades)];
            t.apply_bot_turn(1., |game| game.bot_turn_with(&mut Fixed(Action::Gamble)));
            t
        };
        let success = play(Rank::Nine);
        let failure = play(Rank::Four);
        let clear = play(Rank::Ten);
        let before = success.frame(STOCK, 1.07);
        assert_eq!(before, failure.frame(STOCK, 1.07));
        assert_eq!(before, clear.frame(STOCK, 1.07));
        assert_eq!(before.flights[0].face, None);
        let after = failure.frame(STOCK, 1.23);
        assert!(after.flights.is_empty());
        assert_eq!(after.pickup.map(|(_, n, c)| (n, c.rank)), Some((2, Rank::Four)));
        assert!(success.frame(STOCK, 1.23).pickup.is_none());
    }

    #[test]
    fn animated_auto_draw_continues_manual_house_moves_and_standard_stacks() {
        for rules in [RuleSet::House, RuleSet::Standard] {
            let mut t = Table::from_seed(0., false, rules, palace::DealSize::STANDARD, 38521);
            let button = if rules == RuleSet::House {
                assert!(t.game.move_setup_card(0, Some(2)));
                assert!(t.game.setup_empty(0));
                TAKE
            } else {
                assert!(t.game.stack_open(0, 0, 0));
                t.stacking = true;
                AUTO_DRAW
            };
            let mut expected = t.game.clone();
            assert!(expected.auto_draw_setup().unwrap() > 0);
            t.step(Input { pointer: button.center(), click: true, ..Input::default() }, 10.);
            let mut returns = 0;
            let mut draws = 0;
            for frame in 1..100 {
                if t.auto_draw_run.is_none() {
                    break;
                }
                let now = 10. + frame as f64;
                assert!(!t.controls(now).play.enabled);
                assert!(!t.can_change_rules());
                returns += t.setup_returns.len();
                draws += usize::from(t.moving_refill().is_some());
                t.frame(Vec2::ZERO, now);
                t.advance_motion(now);
            }
            assert!(t.auto_draw_run.is_none());
            assert!(draws > 0);
            assert_eq!(returns > 0, rules == RuleSet::House);
            assert_eq!(t.game.stock, expected.stock);
            assert_eq!(t.game.players[0].hand, expected.players[0].hand);
            for i in 0..2 {
                assert_eq!(t.game.players[i].open, expected.players[i].open);
            }
        }
    }

    #[test]
    fn auto_draw_requires_manual_placement_and_help_blocks_start() {
        let mut t = house();
        assert_eq!(t.controls(1.).take.unwrap().label, "Auto draw");
        let hit = |r: macroquad::prelude::Rect| Input { pointer: vec2(r.x + 5., r.y + 5.), click: true, ..Input::default() };
        t.step(hit(TAKE), 1.);
        assert!(!t.stacking);
        assert!(t.auto_draw_run.is_some());
        assert!(!t.game.players[0].open.is_empty());
        assert!(!t.controls(1.).take.unwrap().enabled);
        t.step(Input { motion: true, ..Input::default() }, 1.5);
        assert!(t.auto_draw_run.is_none());
        assert_eq!(t.vacancies().count(), 3);
        assert!(t.controls(1.5).take.unwrap().enabled);
        t.step(Input { confirm: true, ..Input::default() }, 1.6);
        assert!(t.game.setup);
        t.reduced_motion = true;
        for slot in [2, 0, 1] {
            let from = t.hand_row(0)[0] + vec2(5., 30.);
            let to = t.board_row(0, true)[slot] + vec2(10., 3.);
            t.setup_pointer(from, true, true, false, 1.7);
            t.setup_pointer(from, false, false, true, 1.8);
            t.setup_pointer(to, true, true, false, 1.9);
        }
        t.step(hit(HELP), 2.1);
        assert!(!t.frame(Vec2::ZERO, 2.1).controls.play.enabled);
        t.step(hit(PLAY), 2.2);
        assert!(t.game.setup);
        t.step(hit(CLOSE), 2.3);
        assert!(t.frame(Vec2::ZERO, 2.3).controls.play.enabled);
        t.step(hit(PLAY), 2.4);
        assert!(!t.game.setup);
    }

    #[test]
    fn concealed_permutations_preserve_the_entire_card_layer_and_tooltip() {
        let mut t = house();
        t.counting = true;
        let pointer = STOCK + vec2(5., 5.);
        let first = t.frame(pointer, 1.);
        assert!(first.tooltip.is_some());
        let (cards, tooltip) = (first.cards, first.tooltip);
        std::mem::swap(&mut t.game.stock[0], &mut t.game.players[1].hand[0]);
        t.game.players[1].hand.reverse();
        t.game.players[0].hidden.reverse();
        let other = t.frame(pointer, 1.);
        assert_eq!(other.cards, cards);
        assert_eq!(other.tooltip, tooltip);
    }
}
