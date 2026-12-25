//! In-play pointer capture. A tap uses the normal quick-click path; a
//! deliberate drag commits only over the play pile. Hidden cards stay backs.
use super::{view::DragView, Table};
use crate::{box_rect, layout};
use macroquad::prelude::{vec2, Vec2};
use palace::{Card, Zone};

/// In portrait, letting go this far above the start plays the card.
const FLICK: f32 = 60.;

#[derive(Clone, Copy)]
struct HeldCard {
    index: usize,
    offset: Vec2,
    face: Option<Card>,
}

struct PlayMove {
    cards: Vec<HeldCard>,
    selection: Vec<usize>,
    top: usize,
}

pub(super) struct Grab {
    zone: Zone,
    press: Vec2,
    dragged: bool,
    move_: Option<PlayMove>,
}

impl Grab {
    pub(super) fn hides(&self, who: usize, zone: Zone, index: usize) -> bool {
        who == 0 && zone == self.zone && self.move_.as_ref().is_some_and(|m| m.cards.iter().any(|c| c.index == index))
    }

    pub(super) fn preview(&self, pointer: Vec2) -> DragView {
        let cards = self.move_.iter().flat_map(|m| m.cards.iter().map(|c| (pointer + c.offset, c.face))).collect();
        DragView { target_area: self.move_.as_ref().map(|_| box_rect(layout::pile())), cards }
    }

    pub(super) fn hint(&self) -> &'static str {
        match (&self.move_, self.zone) {
            (None, _) => "This card or selection cannot be played.",
            (_, Zone::Hidden) => "Drop on the pile to reveal this card.",
            _ => "Drop on the pile to play.",
        }
    }

    fn commit(self, t: &mut Table, pointer: Vec2, now: f64) {
        let Some(m) = self.move_ else {
            return;
        };
        let flicked = layout::portrait().is_some() && self.press.y - pointer.y > FLICK;
        if !(flicked || box_rect(layout::pile()).contains(pointer)) || self.zone != t.game.zone() {
            return;
        }
        let hidden = self.zone == Zone::Hidden;
        // Recheck legality at drop. For hidden cards this tests zone/slot
        // only; the engine makes the blind reveal at the actual play.
        if (hidden && !t.game.can_play(m.top)) || (!hidden && t.game.selected_top(&m.selection).is_none()) {
            return;
        }
        t.selected = if hidden { Vec::new() } else { m.selection };
        t.play(hidden.then_some(m.top), now);
        if let Some(f) = &mut t.flight {
            let at = |c: &HeldCard| pointer + c.offset;
            if let Some(top) = m.cards.iter().find(|c| c.index == m.top) {
                f.from = at(top);
            }
            // Reuse the engine's exact landing order, including for runs.
            for (p, face) in &mut f.leading {
                if let Some(c) = m.cards.iter().find(|c| c.face == Some(*face)) {
                    *p = at(c);
                }
            }
        }
    }
}

impl Table {
    /// Fingers wobble more than a mouse.
    pub(super) fn drag_threshold(&self) -> f32 {
        if self.tap_lifts {
            10.
        } else {
            5.
        }
    }

    pub(super) fn play_drag(&self) -> Option<&Grab> {
        self.play_grab.as_ref().filter(|g| g.dragged)
    }

    fn play_grab_at(&self, m: Vec2) -> Option<Grab> {
        let zone = self.game.zone();
        let i = self.own_card_at(zone, m)?;
        // A marked member means the player is moving that selection.
        // Never silently play one card out of an incomplete run.
        let selection = if zone != Zone::Hidden && self.selected.contains(&i) { self.selected.clone() } else { vec![i] };
        let top = if zone == Zone::Hidden { self.game.can_play(i).then_some(i) } else { self.game.selected_top(&selection) };
        let move_ = top.map(|top| {
            let points = self.zone_row(0, zone);
            let player = &self.game.players[0];
            let mut cards: Vec<_> = selection
                .iter()
                .map(|&index| {
                    let lift = if zone != Zone::Hidden && self.selected.contains(&index) { layout::lift() } else { 0. };
                    let face = match zone {
                        Zone::Open => Some(player.open[index]),
                        Zone::Hand => Some(player.hand[index]),
                        Zone::Hidden => None,
                    };
                    HeldCard { index, offset: points[index] - vec2(0., lift) - m, face }
                })
                .collect();
            // The clicked card remains visibly under the pointer if the
            // hand fan overlaps. Flights use the independent engine order.
            cards.sort_by_key(|card| card.index == i);
            PlayMove { cards, selection, top }
        });
        Some(Grab { zone, press: m, dragged: false, move_ })
    }

    pub(super) fn play_pointer(&mut self, m: Vec2, press: bool, down: bool, release: bool, now: f64) {
        if self.help || self.game.setup || self.game.turn != 0 || self.game.is_finished() || self.in_motion(now) {
            self.play_grab = None;
            return;
        }
        if press {
            self.play_grab = self.play_grab_at(m);
            if self.play_grab.is_none() {
                self.click_in_play(m, false, now); // includes the independent stock shortcut
                return;
            }
        }
        let Some(mut grab) = self.play_grab.take() else {
            return;
        };
        grab.dragged |= m.distance(grab.press) >= self.drag_threshold();
        if release {
            if grab.dragged {
                grab.commit(self, m, now);
            } else if self.tap_lifts {
                self.lift_card(grab.press, now);
            } else {
                self.click_in_play(grab.press, false, now);
            }
        } else if down {
            self.play_grab = Some(grab);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::input::Input;
    use super::*;
    use crate::{PILE, STOCK};
    use palace::{Game, RuleSet};

    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    fn table(rules: RuleSet, reduced: bool) -> Table {
        let mut t = Table::new(0., reduced);
        t.game = Game::new(261);
        assert!(t.game.set_rules(rules));
        t.game.setup = false;
        t.game.turn = 0;
        t.game.stock.clear();
        t.game.pile = vec![c(4, 3)];
        t.game.players[0].hand = vec![c(12, 0), c(5, 1), c(7, 2)];
        t.game.players[0].open.clear();
        t.game.players[1].open.clear();
        t
    }

    fn press(t: &mut Table, point: Vec2, now: f64) {
        t.step(Input { pointer: point, click: true, down: true, ..Input::default() }, now);
    }

    fn move_to(t: &mut Table, point: Vec2, now: f64) {
        t.step(Input { pointer: point, down: true, ..Input::default() }, now);
    }

    fn release(t: &mut Table, point: Vec2, now: f64) {
        t.step(Input { pointer: point, release: true, ..Input::default() }, now);
    }

    #[test]
    fn drag_sorted_single_never_draws_the_card_twice_and_tap_remains_quick() {
        for reduced in [false, true] {
            let mut t = table(RuleSet::Standard, reduced);
            let take = t.hand_row(0)[0] + vec2(15., 35.);
            let hover = vec2(628., 340.);
            let drop = PILE + vec2(15., 35.);
            press(&mut t, take, 1.);
            assert_eq!(t.game.pile.len(), 1);
            move_to(&mut t, hover, 1.1);
            {
                let frame = t.frame(hover, 1.1);
                let grab = frame.drag.as_ref().unwrap();
                assert_eq!(grab.cards, [(hover - vec2(15., 35.), Some(c(12, 0)))]);
                assert_eq!(grab.target_area, Some(box_rect(PILE)));
                assert!(!frame.cards.iter().any(|card| card.face == Some(c(12, 0))));
                assert!(!frame.controls.play.enabled);
            }
            release(&mut t, drop, 1.2);
            assert!(t.play_grab.is_none());
            assert_eq!(t.game.pile, [c(4, 3), c(12, 0)]);
            if !reduced {
                assert_eq!(t.flight.as_ref().unwrap().from, PILE);
                assert_eq!(t.frame(drop, 1.2).pile, (1, Some(c(4, 3))));
            } else {
                assert!(t.flight.is_none());
            }

            let mut t = table(RuleSet::Standard, reduced);
            let tap = t.hand_row(0)[1] + vec2(20., 25.);
            press(&mut t, tap, 1.);
            release(&mut t, tap + vec2(1., 1.), 1.05);
            assert_eq!(t.game.pile.last(), Some(&c(5, 1)));
        }
    }

    #[test]
    fn dragging_any_marked_card_plays_the_entire_group_in_engine_order() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            let mut t = table(rules, false);
            let ranks = if rules == RuleSet::Standard { [5, 5, 5] } else { [6, 5, 7] };
            t.game.players[0].hand = vec![c(ranks[0], 0), c(ranks[1], 1), c(ranks[2], 2), c(12, 3)];
            // Grab the last entry in a reverse-ordered group, displacing ghost order.
            t.selected = vec![2, 1, 0];
            let top = t.game.selected_top(&t.selected).unwrap();
            let top_face = t.game.players[0].hand[top];
            let land = PILE + vec2(20., 45.);
            let from = t.hand_row(0)[2] + vec2(20., 37.);
            press(&mut t, from, 1.);
            move_to(&mut t, land, 1.1);
            let ghost = t.frame(land, 1.1).drag.unwrap();
            assert_eq!(ghost.cards.len(), 3);
            release(&mut t, land, 1.2);
            let f = t.flight.as_ref().unwrap();
            assert_eq!(f.face, Some(top_face));
            assert_eq!(f.from, ghost.cards.iter().find(|c| c.1 == Some(top_face)).unwrap().0);
            assert_eq!(f.leading.len(), 2);
            for (p, face) in &f.leading {
                assert!(ghost.cards.contains(&(*p, Some(*face))));
            }
            assert_eq!(t.game.pile.len(), 4);
        }
    }

    #[test]
    fn off_pile_cancel_or_illegal_drag_has_no_play_and_preserves_marks() {
        let mut t = table(RuleSet::House, true);
        let mut marks = vec![0];
        t.selected.clone_from(&marks);
        let drag_on = t.hand_row(0)[0] + vec2(20., 35.);
        press(&mut t, drag_on, 1.);
        move_to(&mut t, PILE, 1.1);
        t.step(Input { pointer: PILE, down: true, cancel: true, ..Input::default() }, 1.2);
        release(&mut t, PILE, 1.3);
        assert_eq!(t.selected, marks);
        press(&mut t, drag_on, 2.);
        move_to(&mut t, STOCK, 2.1);
        release(&mut t, STOCK, 2.2);
        assert_eq!(t.selected, marks);
        assert_eq!(t.game.pile.len(), 1);

        t.game.pile.push(c(14, 3));
        t.selected.clear();
        marks.clear();
        let card = t.hand_row(0)[1] + vec2(20., 35.);
        press(&mut t, card, 3.);
        move_to(&mut t, PILE, 3.1);
        assert!(t.frame(PILE, 3.1).drag.unwrap().cards.is_empty());
        release(&mut t, PILE, 3.2);
        assert_eq!(t.selected, marks);
        assert_eq!(t.game.pile.len(), 2);
    }

    #[test]
    fn open_card_drag_works_and_hidden_drag_shows_only_a_back() {
        let mut t = table(RuleSet::Standard, true);
        t.game.players[0].hand.clear();
        t.game.players[0].open = vec![c(8, 0), c(13, 1)];
        let start = t.board_row(0, false)[0] + vec2(21., 38.);
        press(&mut t, start, 1.);
        release(&mut t, PILE + vec2(21., 38.), 1.1);
        assert_eq!(t.game.pile.last(), Some(&c(8, 0)));

        let mut a = table(RuleSet::Standard, false);
        let mut b = table(RuleSet::Standard, false);
        for (t, hidden) in [(&mut a, c(11, 0)), (&mut b, c(5, 0))] {
            t.game.players[0].hand.clear();
            t.game.players[0].open.clear();
            t.game.players[0].hidden = vec![hidden];
            let start = t.board_row(0, true)[0] + vec2(21., 38.);
            press(t, start, 1.);
            move_to(t, PILE + vec2(21., 38.), 1.1);
        }
        let target = PILE + vec2(21., 38.);
        assert_eq!(a.frame(target, 1.1), b.frame(target, 1.1));
        assert_eq!(a.frame(target, 1.1).drag.unwrap().cards, [(PILE, None)]);
        release(&mut a, target, 1.2);
        assert_eq!(a.frame(target, 1.2).flights[0].face, None);
        assert_eq!(a.frame(target, 1.38).flights[0].face, Some(c(11, 0)));
    }
    #[test]
    fn dragging_a_marked_partial_run_never_plays_a_singleton() {
        let mut t = table(RuleSet::House, true);
        t.game.players[0].hand.push(c(6, 0));
        t.selected = vec![1, 2]; // 5,7 is a markable but incomplete run.
        assert!(t.game.can_mark_run(&t.selected));
        let p = t.hand_row(0)[1] + vec2(20., 35.);
        press(&mut t, p, 1.);
        move_to(&mut t, PILE, 1.1);
        assert!(t.frame(PILE, 1.1).drag.unwrap().cards.is_empty());
        release(&mut t, PILE, 1.2);
        assert_eq!(t.selected, [1, 2]);
        assert_eq!(t.game.pile, [c(4, 3)]);
    }
}
