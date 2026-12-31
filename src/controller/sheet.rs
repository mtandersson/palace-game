//! Portrait bottom sheets. They replace the wide layout's header buttons and
//! the details that a mouse finds by hovering.
use super::input::{Controls, Input};
use super::tooltip::{count_tooltip_ranks, pile_groups, play_summary, CountHover, Tooltip};
use super::view::{PileCounts, SheetView};
use super::{layout, Table};
use crate::box_rect;
use macroquad::prelude::Vec2;
use palace::counting::{CardKnowledge, Concealed};
use palace::Zone;

/// The portrait play button once the game is over.
pub(crate) const NEW_GAME: &str = "New game";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sheet {
    Menu,
    Pile,
    /// What card counting tells about cards that nobody has turned over.
    Odds(Concealed),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuRow {
    Autoplay,
    Finish,
    Counting,
    Rules,
    /// Endgame tables and offline status live in the web page itself.
    Storage,
}

impl Table {
    pub(super) fn has_take(&self) -> bool {
        !self.game.is_finished() && (!self.game.setup || self.game.rules() == palace::RuleSet::House)
    }

    pub(super) fn menu_rows(&self) -> Vec<(MenuRow, Option<bool>)> {
        let mut rows = Vec::new();
        if !self.finish.active && !self.game.setup && self.game.rules() == palace::RuleSet::Standard && !self.game.is_finished() {
            rows.push((MenuRow::Autoplay, Some(self.autoplay)));
        }
        if self.finish_available() {
            rows.push((MenuRow::Finish, Some(self.finish.active)));
        }
        rows.push((MenuRow::Counting, Some(self.counting)));
        rows.push((MenuRow::Rules, None));
        if cfg!(target_arch = "wasm32") {
            rows.push((MenuRow::Storage, None));
        }
        rows
    }

    /// Handle an open sheet, or a tap that opens one. An open sheet pauses the
    /// computer and covers the table. Returns true when it used the input.
    pub(super) fn sheet_input(&mut self, keys: &Input, now: f64) -> bool {
        let Some(p) = layout::portrait() else {
            self.sheet = None;
            return false;
        };
        let m = keys.pointer;
        let Some(sheet) = self.sheet else {
            if self.help || !keys.click {
                return false;
            }
            if p.menu().contains(m) {
                self.sheet = Some(Sheet::Menu);
            } else if let Some(sheet) = self.details_at(m, now) {
                self.sheet = Some(sheet);
            } else {
                return false;
            }
            self.grab = None;
            self.play_grab = None;
            return true;
        };
        self.advance_motion(now);
        if keys.cancel || (keys.click && sheet != Sheet::Menu) {
            self.sheet = None;
            if !keys.cancel
                && sheet == Sheet::Odds(Concealed::Stock)
                && !self.finish.active
                && self.can_gamble()
                && p.primary(true).contains(m)
            {
                self.selected.clear();
                self.play(None, now);
            }
        } else if keys.click {
            let rows = self.menu_rows();
            let rects = p.sheet_rows(rows.len());
            if p.primary(false).contains(m) {
                self.open_new_game(true);
            } else if let Some(i) = rects.iter().position(|r| r.contains(m)) {
                match rows[i].0 {
                    MenuRow::Autoplay => {
                        if !self.finish.active {
                            self.autoplay = !self.autoplay;
                        }
                    }
                    MenuRow::Finish => {
                        self.toggle_finish();
                        self.sheet = None;
                    }
                    MenuRow::Counting => self.counting = !self.counting,
                    MenuRow::Rules => {
                        self.sheet = None;
                        self.help = true;
                    }
                    MenuRow::Storage => {
                        self.sheet = None;
                        open_storage();
                    }
                }
            } else if m.y < rects[0].y {
                self.sheet = None;
            }
        }
        true
    }

    /// The sheet with the details that hovering at this point shows elsewhere.
    fn details_at(&self, m: Vec2, now: f64) -> Option<Sheet> {
        if self.in_motion(now) {
            return None;
        }
        let knowledge = if self.counting { self.game.card_knowledge(0) } else { None };
        if box_rect(layout::pile()).contains(m) {
            let cleared = knowledge.is_some_and(|k| !k.cleared.is_empty());
            return (!self.game.pile.is_empty() || cleared).then_some(Sheet::Pile);
        }
        // Before the start, taps on these cards arrange the table.
        let knowledge = knowledge.filter(|_| !self.game.setup && !self.game.is_finished())?;
        let on = |row: Vec<Vec2>| row.into_iter().any(|at| box_rect(at).contains(m));
        let on_table = |who| on(self.zone_row(who, Zone::Hidden)) || on(self.zone_row(who, Zone::Open));
        let zone = if box_rect(layout::stock()).contains(m) {
            Concealed::Stock
        } else if on(self.hand_row(1)) {
            Concealed::OpponentHand
        } else if knowledge.hidden_count[1] > 0 && on_table(1) {
            Concealed::Board
        } else if knowledge.hidden_count[1] == 0
            && (self.game.turn != 0 || self.game.zone() == Zone::Hand)
            && on(self.zone_row(0, Zone::Hidden))
        {
            // A tap on your own card must stay a play when it can be one.
            Concealed::Board
        } else {
            return None;
        };
        let known = zone == Concealed::OpponentHand && !knowledge.known_opponent_hand.is_empty();
        (known || !knowledge.odds(zone).is_empty()).then_some(Sheet::Odds(zone))
    }

    pub(super) fn sheet_view(&self, knowledge: Option<&CardKnowledge>) -> Option<SheetView> {
        Some(match self.sheet? {
            Sheet::Menu => SheetView::Menu { rows: self.menu_rows() },
            Sheet::Pile => {
                let mut groups = pile_groups(&self.game.pile, self.game.public_history());
                if !self.counting {
                    groups.truncate(1);
                }
                let counts = knowledge.map(|k| PileCounts {
                    unseen: count_tooltip_ranks(&k.unknown),
                    cleared: count_tooltip_ranks(&k.cleared),
                    known_hand: k.known_opponent_hand.clone(),
                });
                SheetView::Pile { groups, counts }
            }
            Sheet::Odds(zone) => {
                let k = knowledge?;
                SheetView::Odds {
                    odds: Tooltip::project(CountHover::Unknown(zone), k, self.game.gamble_outcomes(0)),
                    known_hand: if zone == Concealed::OpponentHand { k.known_opponent_hand.clone() } else { Vec::new() },
                    draw: zone == Concealed::Stock && self.can_gamble(),
                }
            }
        })
    }

    pub(super) fn play_label(&self, controls: &Controls) -> Option<String> {
        layout::portrait()?;
        if self.game.is_finished() {
            return Some(NEW_GAME.into());
        }
        if self.game.setup || self.new_game.is_some() {
            return None;
        }
        if self.game.turn != 0 {
            return Some("Computer's turn".into());
        }
        if !self.selected.is_empty() && self.game.selected_top(&self.selected).is_some() {
            let player = &self.game.players[0];
            let cards = if self.game.zone() == Zone::Open { &player.open } else { &player.hand };
            let cards: Vec<_> = self.selected.iter().map(|&i| cards[i]).collect();
            return Some(format!("Play {}", play_summary(&cards)));
        }
        (self.selected.is_empty() && controls.mine && !controls.play.enabled)
            .then(|| if self.has_play() { "Choose a card" } else { "No card to play" }.into())
    }
}

#[cfg(target_arch = "wasm32")]
fn open_storage() {
    #[link(wasm_import_module = "env")]
    extern "C" {
        fn palace_storage();
    }
    // SAFETY: the page only shows its own panel.
    unsafe { palace_storage() }
}

#[cfg(not(target_arch = "wasm32"))]
fn open_storage() {}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::prelude::{vec2, Vec2};
    use palace::{Card, Rank, RuleSet, Suit};

    /// A phone with the browser's own bars showing.
    const SCREEN: Vec2 = vec2(390., 664.);

    fn c(rank: u8, suit: u8) -> Card {
        Card::new(Rank::try_from(rank).unwrap(), Suit::ALL[suit as usize])
    }

    /// A 4 on the pile. The hand holds 3, 8, 8 and queen.
    fn table(rules: RuleSet) -> Table {
        let mut t = Table::new(0., true);
        t.game = palace::Game::with_rules(7, rules, palace::DealSize::STANDARD);
        t.game.setup = false;
        t.game.turn = 0;
        t.game.players[0].hand = vec![c(12, 3), c(8, 0), c(3, 0), c(8, 1)];
        t.game.pile = vec![c(4, 2)];
        t.fit_layout(SCREEN, true);
        t
    }

    fn tap(t: &mut Table, at: Vec2, now: f64) {
        let input = |click, release| Input { pointer: at, tap_lifts: true, click, down: click, release, ..Input::default() };
        t.step(input(true, false), now);
        t.step(input(false, true), now + 0.05);
        t.fit_layout(SCREEN, true);
    }

    fn hand(t: &Table, index: usize) -> Vec2 {
        t.hand_row(0)[index] + vec2(6., 20.)
    }

    fn tap_hand(t: &mut Table, index: usize, now: f64) {
        tap(t, hand(t, index), now);
    }

    #[test]
    fn taps_raise_a_pair_and_the_button_plays_it() {
        let mut t = table(RuleSet::Standard);
        tap_hand(&mut t, 0, 1.);
        assert_eq!(t.selected, [0]);
        tap_hand(&mut t, 1, 2.); // another rank starts over
        tap_hand(&mut t, 3, 3.);
        assert_eq!(t.selected, [1, 3]);
        assert_eq!(t.game.pile.len(), 1);
        assert_eq!(t.frame(Vec2::ZERO, 3.5).play_label.as_deref(), Some("Play two 8s"));
        tap_hand(&mut t, 3, 4.); // lowers it again
        assert_eq!(t.selected, [1]);
        tap_hand(&mut t, 3, 5.);
        tap(&mut t, layout::ui(true).play.center(), 6.);
        assert!(t.game.pile.len() >= 3 && t.game.pile[1..3].iter().all(|card| card.rank == Rank::Eight));
    }

    #[test]
    fn a_blocked_card_explains_itself_and_never_moves() {
        let mut t = table(RuleSet::Standard);
        tap_hand(&mut t, 2, 1.);
        assert!(t.selected.is_empty() && t.game.pile.len() == 1);
        assert_eq!(t.message, format!("{} cannot go on {}.", c(3, 0), c(4, 2)));
    }

    #[test]
    fn house_taps_build_a_straight() {
        let mut t = table(RuleSet::House);
        t.game.players[0].hand = vec![c(5, 0), c(6, 1), c(7, 2), c(12, 0)];
        for (i, now) in [(0, 1.), (1, 2.), (2, 3.)] {
            tap_hand(&mut t, i, now);
        }
        assert_eq!(t.selected, [0, 1, 2]);
        tap_hand(&mut t, 3, 4.);
        assert_eq!(t.selected, [3]);
    }

    #[test]
    fn flicking_up_plays_but_a_short_drag_does_not() {
        for (up, played) in [(30., false), (90., true)] {
            let mut t = table(RuleSet::Standard);
            let from = hand(&t, 0);
            let input = |pointer| Input { pointer, tap_lifts: true, ..Input::default() };
            t.step(Input { click: true, down: true, ..input(from) }, 1.);
            t.step(Input { down: true, ..input(from - vec2(0., up)) }, 1.1);
            t.step(Input { release: true, ..input(from - vec2(0., up)) }, 1.2);
            assert_eq!(t.game.pile.contains(&c(12, 3)), played);
        }
    }

    #[test]
    fn sheets_open_pause_the_computer_and_close() {
        let mut t = table(RuleSet::Standard);
        let p = layout::portrait().unwrap();
        tap(&mut t, layout::pile() + vec2(20., 20.), 1.);
        assert!(matches!(t.frame(Vec2::ZERO, 1.1).sheet, Some(SheetView::Pile { counts: None, .. })));
        tap(&mut t, vec2(20., 300.), 2.);
        assert_eq!(t.sheet, None);

        t.game.turn = 1;
        tap(&mut t, p.menu().center(), 3.);
        let before = t.game.observation();
        t.step(Input::default(), 30.);
        assert_eq!(t.game.observation(), before);
        let rows = t.menu_rows();
        let at = rows.iter().position(|(row, _)| *row == MenuRow::Counting).unwrap();
        tap(&mut t, p.sheet_rows(rows.len())[at].center(), 31.);
        assert!(t.counting && t.sheet == Some(Sheet::Menu));
        tap(&mut t, p.primary(false).center(), 32.);
        assert!(t.new_game.is_some() && t.sheet.is_none());
    }

    #[test]
    fn counting_shows_the_odds_that_hovering_shows() {
        let mut t = table(RuleSet::Standard);
        t.game = palace::Game::with_rules(7, RuleSet::Standard, palace::DealSize::STANDARD);
        t.game.setup = false;
        t.game.turn = 0; // anything can lead, so a blind draw is not allowed
        t.fit_layout(SCREEN, true);
        let places = [
            (Concealed::Stock, layout::stock() + vec2(20., 20.)),
            (Concealed::OpponentHand, t.hand_row(1)[0] + vec2(4., 20.)),
            (Concealed::Board, t.zone_row(1, Zone::Open)[0] + vec2(20., 30.)),
            (Concealed::Board, t.zone_row(1, Zone::Open)[2] + vec2(20., 30.)),
        ];
        for (zone, at) in places {
            t.counting = false;
            tap(&mut t, at, 1.);
            assert_eq!(t.sheet, None, "the odds belong to card counting");
            t.counting = true;
            tap(&mut t, at, 1.);
            let Some(SheetView::Odds { odds: Some(odds), draw: false, .. }) = t.frame(Vec2::ZERO, 1.1).sheet else {
                panic!("no odds for {zone:?}");
            };
            let knowledge = t.game.card_knowledge(0).unwrap();
            assert_eq!(Some(odds), Tooltip::project(CountHover::Unknown(zone), &knowledge, None));
            tap(&mut t, vec2(20., 300.), 1.);
            assert_eq!(t.sheet, None);
        }
        // Your own face-down cards tell the same once theirs are gone.
        let own = t.zone_row(0, Zone::Hidden)[0] + vec2(20., 3.);
        tap(&mut t, own, 1.);
        assert_eq!(t.sheet, None);
        let gone = std::mem::take(&mut t.game.players[1].hidden);
        t.game.stock.extend(gone);
        tap(&mut t, own, 1.);
        assert_eq!(t.sheet, Some(Sheet::Odds(Concealed::Board)));
    }

    #[test]
    fn counting_shows_the_chance_before_a_blind_draw() {
        for draws in [false, true] {
            let mut t = table(RuleSet::House);
            t.game = palace::Game::with_rules(7, RuleSet::House, palace::DealSize::STANDARD);
            t.game.setup = false;
            t.game.turn = 0;
            t.game.pile.push(t.game.stock.pop().unwrap());
            t.counting = true;
            t.fit_layout(SCREEN, true);
            assert!(t.can_gamble());
            let stock = t.game.stock.len();
            let frame = t.frame(Vec2::ZERO, 1.);
            assert!(frame.draw_chance.is_some_and(|chance| chance > 0. && chance < 1.));
            tap(&mut t, layout::stock() + vec2(20., 20.), 1.);
            assert!(matches!(t.frame(Vec2::ZERO, 1.1).sheet, Some(SheetView::Odds { draw: true, .. })));
            assert_eq!(t.game.stock.len(), stock);
            let p = layout::portrait().unwrap();
            tap(&mut t, if draws { p.primary(true) } else { p.secondary() }.center(), 2.);
            assert_eq!(t.sheet, None);
            assert_eq!(t.game.stock.len() < stock, draws);
        }
    }

    #[test]
    fn counting_keeps_cleared_cards_in_reach_of_an_empty_pile() {
        let mut t = table(RuleSet::Standard);
        t.game.players[0].hand[0] = c(10, 3);
        assert!(t.game.play(&[0]) && t.game.pile.is_empty());
        let pile = layout::pile() + vec2(20., 20.);
        tap(&mut t, pile, 1.);
        assert_eq!(t.sheet, None);
        t.counting = true;
        tap(&mut t, pile, 2.);
        let Some(SheetView::Pile { groups, counts: Some(counts) }) = t.frame(Vec2::ZERO, 2.1).sheet else {
            panic!("no counts");
        };
        assert!(groups.is_empty());
        assert_eq!(counts.cleared[Rank::Four.index()], 1);
    }

    #[test]
    fn a_finished_game_offers_the_next_one() {
        let mut t = table(RuleSet::Standard);
        t.game.winner = Some(0);
        assert_eq!(t.frame(Vec2::ZERO, 1.).play_label.as_deref(), Some(NEW_GAME));
        tap(&mut t, layout::portrait().unwrap().primary(false).center(), 2.);
        assert!(t.new_game.is_some());
    }

    #[test]
    fn touch_can_mark_a_pair_on_the_wide_table_too() {
        let mut t = table(RuleSet::Standard);
        layout::update(vec2(1000., 720.), true, 3, 4);
        for (i, now) in [(1, 1.), (3, 2.)] {
            let at = t.hand_row(0)[i] + vec2(6., 20.);
            t.step(Input { pointer: at, tap_lifts: true, click: true, down: true, ..Input::default() }, now);
            t.step(Input { pointer: at, tap_lifts: true, release: true, ..Input::default() }, now + 0.1);
        }
        assert_eq!(t.selected, [1, 3]);
    }

    /// Play whole games by tapping only what the screen offers.
    #[test]
    fn whole_games_can_be_played_with_taps_alone() {
        for (seed, rules) in [(3, RuleSet::Standard), (4, RuleSet::House), (5, RuleSet::House)] {
            let size = if seed == 5 { palace::DealSize::ALL[7] } else { palace::DealSize::STANDARD };
            let mut t = Table::new(0., true);
            t.game = palace::Game::with_rules(seed, rules, size);
            t.fit_layout(SCREEN, true);
            let mut now = 1.;
            tap(&mut t, layout::ui(true).play.center(), now);
            for _ in 0..3000 {
                if t.game.is_finished() {
                    break;
                }
                now += 3.;
                t.step(Input { tap_lifts: true, ..Input::default() }, now);
                t.fit_layout(SCREEN, true);
                if t.game.turn != 0 || t.in_motion(now) {
                    continue;
                }
                let zone = t.game.zone();
                let count = t.game.players[0].row(zone).len();
                let ui = layout::ui(t.has_take());
                let before = t.game.observation();
                if zone != Zone::Hidden {
                    if let Some(i) = (0..count).find(|&i| t.game.can_play(i)) {
                        let at = t.zone_row(0, zone)[i];
                        tap(&mut t, at + vec2(4., 12.), now);
                        assert_eq!(t.selected, [i]);
                        tap(&mut t, ui.play.center(), now + 0.5);
                    } else {
                        tap(&mut t, ui.take.center(), now);
                    }
                } else {
                    let at = t.zone_row(0, zone)[0];
                    tap(&mut t, at + vec2(4., 12.), now);
                }
                assert_ne!(t.game.observation(), before, "{rules:?} got stuck in {zone:?}: {}", t.message);
            }
            assert!(t.game.is_finished() || t.game.is_draw(), "{rules:?} {size:?}");
        }
    }

    #[test]
    fn the_opponents_hand_shows_backs_and_only_counted_faces() {
        let mut t = table(RuleSet::Standard);
        t.game.stock.clear();
        t.game.players[1].hand = vec![c(9, 0), c(11, 1)];
        t.game.pile = vec![c(4, 2), c(5, 2)];
        let theirs = |t: &Table| {
            let y = layout::hand_row(1, 1)[0].y;
            t.frame(Vec2::ZERO, 50.).cards.iter().filter(|card| card.at.y == y).map(|card| card.face).collect::<Vec<_>>()
        };
        assert_eq!(theirs(&t), [None, None]);
        t.game.turn = 1;
        t.game.players[1].hand = vec![c(3, 0), c(3, 1)];
        assert!(t.game.pickup());
        t.game.turn = 0;
        t.fit_layout(SCREEN, true);
        assert_eq!(theirs(&t), [None; 4]);
        t.counting = true;
        let faces = theirs(&t);
        assert_eq!(faces.iter().flatten().count(), 2);
        assert!(faces.contains(&Some(c(4, 2))) && faces.contains(&Some(c(5, 2))));
    }

    fn setup_table(hand: Vec<Card>) -> Table {
        let mut t = table(RuleSet::Standard);
        t.game.setup = true;
        t.game.pile.clear();
        t.game.players[0].hand = hand;
        t.game.players[0].open = vec![c(5, 0), c(6, 1), c(9, 2)];
        t.game.players[1].open = vec![c(13, 0), c(14, 1), c(11, 2)];
        t.message = crate::controller::setup_drag::START_STANDARD.into();
        t
    }

    fn open(t: &Table, index: usize) -> Vec2 {
        t.board_row(0, false)[index] + vec2(10., 40.)
    }

    fn offers(t: &Table) -> Vec<&'static str> {
        t.frame(Vec2::ZERO, 50.).cards.iter().filter_map(|card| card.offer).collect()
    }

    #[test]
    fn setup_cards_swap_whichever_is_tapped_first() {
        for table_first in [false, true] {
            let mut t = setup_table(vec![c(3, 0), c(12, 1), c(7, 3)]);
            assert!(t.frame(Vec2::ZERO, 50.).message.starts_with("Tap a hand card"));
            let (from, to) = (hand(&t, 1), open(&t, 0));
            tap(&mut t, if table_first { to } else { from }, 51.);
            assert_eq!(offers(&t), ["Swap"; 3]);
            assert!(t.frame(Vec2::ZERO, 51.5).message.starts_with("Now tap"));
            tap(&mut t, if table_first { from } else { to }, 52.);
            assert_eq!(t.game.players[0].open[0], c(12, 1));
            assert_eq!(t.game.players[0].hand[1], c(5, 0));
            assert!(offers(&t).is_empty() && t.picked_open().is_none());
        }
    }

    #[test]
    fn a_second_tap_on_the_same_table_card_lets_go_of_it() {
        let mut t = setup_table(vec![c(3, 0), c(12, 1), c(7, 3)]);
        let at = open(&t, 0);
        tap(&mut t, at, 51.);
        tap(&mut t, at, 52.);
        assert!(t.picked_open().is_none());
        let from = hand(&t, 0);
        tap(&mut t, from, 53.);
        assert_eq!(t.selected, [0]);
        assert_eq!(t.game.players[0].open[0], c(5, 0));
    }

    #[test]
    fn equal_ranks_are_offered_as_a_stack() {
        let mut t = setup_table(vec![c(3, 0), c(6, 3), c(7, 3)]);
        let at = open(&t, 1);
        tap(&mut t, at, 51.);
        assert_eq!(offers(&t).iter().filter(|&&offer| offer == "Stack").count(), 1);
        let from = hand(&t, 1);
        tap(&mut t, from, 52.);
        assert_eq!(t.game.players[0].open[1..3], [c(6, 1), c(6, 3)]);
    }
}
