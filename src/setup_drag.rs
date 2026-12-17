//! Pregame pointer capture. Only a completed, legal drop may change the deal.
use super::*;

const DRAG_THRESHOLD: f32 = 5.;
const RETURN_AREA: Rect = Rect::new(133., 541., 734., 103.);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Hand(usize),
    Extra(usize),
    Base(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Open(usize, usize),
    Hand,
}

#[derive(Clone, Copy)]
pub(super) struct Grab {
    source: Source,
    face: Card,
    pressed: Vec2,
    offset: Vec2,
    dragging: bool,
    extra_end: usize,
}

impl Grab {
    pub(super) fn hides(self, who: usize, zone: Zone, i: usize) -> bool {
        who == 0 && match self.source {
            Source::Hand(h) => zone == Zone::Hand && h == i,
            Source::Extra(o) => zone == Zone::Open && (o..self.extra_end).contains(&i),
            Source::Base(o) => zone == Zone::Open && o == i,
        }
    }

    pub(super) fn allows(self, t: &Table, who: usize, i: usize) -> bool {
        if t.pending_base.is_some() { return false; }
        match self.source {
            Source::Hand(h) => t.hand_drop(h, who, i).is_some(),
            Source::Extra(o) => who == 0 && t.game.can_move_setup_extra(o, i),
            Source::Base(o) => who == 0 && t.game.can_merge_setup_base(o, i),
        }
    }

    fn target(self, t: &Table, m: Vec2) -> Option<Target> {
        if let Source::Extra(o) = self.source {
            if RETURN_AREA.contains(m) && t.game.can_return_setup_extra(o) {
                return Some(Target::Hand);
            }
        }
        for who in 0..2 {
            if let Some(i) = at_point(&t.board_row(who, false), m) {
                return self.allows(t, who, i).then_some(Target::Open(who, i));
            }
        }
        None
    }

    pub(super) fn preview(self, t: &Table, m: Vec2) -> view::DragView {
        let at = m - self.offset;
        if let Source::Extra(i) = self.source {
            let points = t.board_row(0, false);
            let cards = (i..self.extra_end)
                .map(|j| (at + points[j] - points[i], Some(t.game.players[0].open[j])))
                .collect();
            view::DragView { target_area: Some(RETURN_AREA), cards }
        } else {
            view::DragView { target_area: None, cards: vec![(at, Some(self.face))] }
        }
    }

    pub(super) fn hint(self, t: &Table) -> &'static str {
        match self.source {
            Source::Extra(_) => "Drop this group in your hand or on another matching pile.",
            Source::Base(_) => "Drop on a matching pile, then choose a hand card to fill this slot.",
            Source::Hand(_) if t.game.rules() == RuleSet::House =>
                "Matching rank stacks. A different rank replaces the pile.",
            Source::Hand(_) if t.stacking => "Drop on a matching face-up card to stack.",
            Source::Hand(_) => "Drop on one of your unstacked cards to swap.",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BasePlacement {
    from: usize,
    to: usize,
}

enum HandDrop { Stack(usize), Swap, Replace }

impl Table {
    pub(super) fn drag(&self) -> Option<Grab> {
        self.grab.filter(|g| g.dragging)
    }

    fn grab_at(&self, m: Vec2) -> Option<Grab> {
        let p = &self.game.players[0];
        let (source, face, pos, extra_end) = if let Some(i) = self.own_card_at(Zone::Hand, m) {
            let lift = if self.selected.contains(&i) { 8. } else { 0. };
            (Source::Hand(i), p.hand[i], self.hand_row(0)[i] - vec2(0., lift), 0)
        } else {
            let row = self.board_row(0, false);
            let i = at_point(&row, m)?;
            if let Some(range) = self.game.setup_extra_range(i) {
                (Source::Extra(i), p.open[i], row[i], range.end)
            } else if self.can_grab_setup_base(i) {
                (Source::Base(i), p.open[i], row[i], 0)
            } else { return None; }
        };
        Some(Grab { source, face, pressed: m, offset: m - pos, dragging: false, extra_end })
    }

    pub(super) fn can_grab_setup_base(&self, open: usize) -> bool {
        (0..self.game.players[0].open.len()).any(|i| self.game.can_merge_setup_base(open, i))
    }

    pub(super) fn pending_base_from(&self) -> Option<usize> {
        self.pending_base.map(|p| p.from)
    }

    fn base_preview_position(&self, p: BasePlacement, row: &[Vec2]) -> Option<Vec2> {
        let top = self.game.setup_pile_range(p.to)?.end - 1;
        Some(row[top] - vec2(0., 18.)) // fan upward, not into the adjacent pile
    }

    pub(super) fn pending_base_preview(&self) -> Option<view::DragView> {
        let p = self.pending_base?;
        let row = self.board_row(0, false);
        let preview = self.base_preview_position(p, &row)?;
        Some(view::DragView {
            target_area: Some(box_rect(row[p.from])),
            cards: vec![(preview, Some(self.game.players[0].open[p.from]))],
        })
    }

    pub(super) fn cancel_base_placement(&mut self) {
        self.pending_base = None;
        self.grab = None;
        self.message = "Move canceled. Both piles are unchanged.".into();
    }

    pub(super) fn pending_base_pointer(
        &mut self, m: Vec2, press: bool, down: bool, release: bool, now: f64,
    ) {
        let Some(p) = self.pending_base else { return; };
        if press {
            self.grab = self.grab_at(m).filter(|g| matches!(g.source, Source::Hand(_)));
        }
        let Some(mut grab) = self.grab.take() else { return; };
        grab.dragging |= m.distance(grab.pressed) >= DRAG_THRESHOLD;
        if release {
            let Source::Hand(hand) = grab.source else { return; };
            let vacancy = box_rect(self.board_row(0, false)[p.from]);
            if (grab.dragging && vacancy.contains(m))
                || (!grab.dragging && self.own_card_at(Zone::Hand, m) == Some(hand)) {
                let from = if grab.dragging { m - grab.offset } else { grab.pressed - grab.offset };
                self.complete_base_placement(p, hand, from, now);
            }
        } else if down { self.grab = Some(grab); }
    }

    fn complete_base_placement(&mut self, p: BasePlacement, hand: usize, from: Vec2, now: f64) {
        let player = &self.game.players[0];
        let incoming = player.hand[hand];
        let outgoing = player.open[p.from];
        let old = self.board_row(0, false);
        let Some(preview) = self.base_preview_position(p, &old) else { return; };
        let counting = self.before_counting_motion();
        let old_stock = self.game.stock.len();
        if !self.game.merge_setup_base(p.from, p.to, hand) { return; }
        self.pending_base = None;
        self.selected.clear();
        if !self.reduced_motion {
            self.counting_motion = counting;
            let row = self.board_row(0, false);
            let player = &self.game.players[0];
            for (face, origin) in [(incoming, from), (outgoing, preview)] {
                let i = player.open.iter().position(|&c| c == face).expect("both cards landed on the table");
                self.setup_open_moves.push(setup_flight(origin, row[i], face, now));
            }
        }
        self.queue_refills(0, old_stock);
        self.message = if self.game.stock.len() < old_stock {
            "Cards stacked. Your hand was refilled from the stock."
        } else {
            "Cards stacked. The old slot is filled from your hand."
        }.into();
    }

    fn hand_drop(&self, hand: usize, who: usize, open: usize) -> Option<HandDrop> {
        if self.game.rules() == RuleSet::House {
            if who != 0 { return None; }
            if self.game.can_stack_open(hand, who, open) {
                return self.game.setup_pile_range(open).map(|p| HandDrop::Stack(p.end - 1));
            }
            if self.game.can_replace_setup_pile(hand, open) {
                return Some(if self.game.can_swap_open(open) { HandDrop::Swap } else { HandDrop::Replace });
            }
            return None;
        }
        if self.stacking {
            self.game.can_stack_open(hand, who, open).then_some(HandDrop::Stack(open))
        } else {
            (who == 0 && self.game.can_swap_open(open)).then_some(HandDrop::Swap)
        }
    }

    pub(super) fn allows_hand_drop(&self, hand: usize, who: usize, open: usize) -> bool {
        self.hand_drop(hand, who, open).is_some()
    }

    fn click_open(&mut self, i: usize, now: f64) {
        if self.game.rules() == RuleSet::House {
            if let Some(&hand) = self.selected.first() {
                self.apply_hand_drop(hand, 0, i, None, now);
            } else {
                self.message = if self.game.can_return_setup_extra(i) {
                    "Drag this extra and the cards above it to move them."
                } else {
                    "Select a hand card, or drag it onto one of your piles."
                }.into();
            }
        } else if self.stacking { self.stack(0, i, now); }
        else { self.swap(i, now); }
    }

    fn apply_hand_drop(&mut self, hand: usize, who: usize, open: usize, release: Option<Vec2>, now: f64) {
        match self.hand_drop(hand, who, open) {
            Some(HandDrop::Stack(top)) => {
                self.selected = vec![hand];
                self.stack(who, top, now);
                if let (Some(at), Some(f)) = (release, &mut self.flight) { f.from = at; }
            }
            Some(HandDrop::Swap) => {
                self.selected = vec![hand];
                self.swap(open, now);
                if let (Some(at), Some(s)) = (release, &mut self.setup_swap) { s.released_at = Some(at); }
            }
            Some(HandDrop::Replace) => {
                let from = release.unwrap_or_else(|| self.hand_row(0)[hand] - vec2(0., 8.));
                let face = self.game.players[0].hand[hand];
                self.replace_pile(hand, open, face, from, now);
            }
            None => {
                if self.game.rules() == RuleSet::House {
                    self.message = "That pile cannot accept this card right now.".into();
                }
            }
        }
    }

    // Defer selection until release, so a failed drop leaves even the
    // previous click selection intact. A move and release can share a frame.
    pub(super) fn setup_pointer(&mut self, m: Vec2, press: bool, down: bool, release: bool, now: f64) {
        if self.help || !self.game.setup || self.in_motion(now) {
            self.grab = None;
            return;
        }
        if press {
            self.grab = self.grab_at(m);
            if self.grab.is_none() {
                if let Some(i) = at_point(&self.board_row(0, false), m) {
                    self.click_open(i, now);
                } else if self.stacking && self.game.rules() == RuleSet::Standard {
                    if let Some(i) = at_point(&self.board_row(1, false), m) {
                        self.stack(1, i, now);
                    }
                }
                return;
            }
        }
        let Some(mut grab) = self.grab.take() else { return; };
        grab.dragging |= m.distance(grab.pressed) >= DRAG_THRESHOLD;
        if release {
            if !grab.dragging {
                match grab.source {
                    Source::Hand(i) => self.choose(i),
                    Source::Extra(i) | Source::Base(i) => self.click_open(i, now),
                }
            } else if let Some(target) = grab.target(self, m) {
                self.drop_setup_card(grab, target, m - grab.offset, now);
            }
        } else if down {
            self.grab = Some(grab);
        }
    }

    fn drop_setup_card(&mut self, grab: Grab, target: Target, from: Vec2, now: f64) {
        match (grab.source, target) {
            (Source::Hand(i), Target::Open(who, open)) => {
                self.apply_hand_drop(i, who, open, Some(from), now);
            }
            (Source::Extra(i), Target::Hand) => self.drop_extras(i, None, from, now),
            (Source::Extra(i), Target::Open(0, open)) => self.drop_extras(i, Some(open), from, now),
            (Source::Base(i), Target::Open(0, open)) => {
                self.pending_base = Some(BasePlacement { from: i, to: open });
                self.selected.clear();
                self.message = "Click a hand card or drag it to the empty slot. Esc cancels.".into();
            }
            _ => {}
        }
    }

    fn replace_pile(&mut self, hand: usize, open: usize, face: Card, from: Vec2, now: f64) {
        let before = self.before_counting_motion();
        let old_open = self.game.players[0].open.clone();
        let origins = self.board_row(0, false);
        let Some(pile) = self.game.setup_pile_range(open) else { return; };
        let base = pile.start;
        let end = pile.end;
        if !self.game.replace_setup_pile(hand, open) { return; }
        self.selected.clear();
        if !self.reduced_motion {
            self.counting_motion = before;
            let cards = &self.game.players[0].hand;
            let hand_points = self.hand_row(0);
            let board = self.board_row(0, false)[base];
            self.setup_returns.extend((base..end).map(|i| {
                let to = hand_points[cards.len() - (end - base) + (i - base)];
                setup_flight(origins[i], to, old_open[i], now)
            }));
            self.setup_open_moves.push(setup_flight(from, board, face, now));
        }
        self.message = "Pile replaced. All its old cards returned to your hand.".into();
    }

    fn drop_extras(&mut self, first: usize, pile: Option<usize>, from: Vec2, now: f64) {
        let Some(range) = self.game.setup_extra_range(first) else { return; };
        let before = self.before_counting_motion();
        let faces = self.game.players[0].open[range.clone()].to_vec();
        let origins = self.board_row(0, false);
        let changed = if let Some(open) = pile {
            self.game.move_setup_extra(first, open)
        } else {
            self.game.return_setup_extra(first)
        };
        if !changed { return; }
        self.selected.clear();
        if !self.reduced_motion {
            self.counting_motion = before;
            let dest = if pile.is_some() { Zone::Open } else { Zone::Hand };
            let points = self.zone_row(0, dest);
            let cards = if pile.is_some() { &self.game.players[0].open } else { &self.game.players[0].hand };
            let flights = range.zip(faces.iter().copied()).map(|(i, face)| {
                let j = cards.iter().position(|&c| c == face).expect("moved card");
                setup_flight(from + origins[i] - origins[first], points[j], face, now)
            });
            if pile.is_some() { self.setup_open_moves.extend(flights); }
            else { self.setup_returns.extend(flights); }
        }
        self.message = match (faces.len(), pile) {
            (1, Some(_)) => "Card moved to another pile.",
            (_, Some(_)) => "Cards moved to another pile.",
            (1, None) => "Card returned to your hand.",
            (_, None) => "Cards returned to your hand.",
        }.into();
    }
}

fn setup_flight(from: Vec2, to: Vec2, face: Card, began: f64) -> Flight {
    Flight { from, to, face: Some(face), began, duration: 0.42, flip: false,
        prior_pile: None, leading: Vec::new(), pickup: None, reveal_portion: 1. }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(reduced: bool) -> Table {
        let mut t = Table::new(0., reduced);
        t.game = Game::new(38521);
        t
    }

    fn drag(t: &mut Table, from: Vec2, to: Vec2, now: f64) {
        t.setup_pointer(from, true, true, false, now);
        assert!(t.drag().is_none());
        t.setup_pointer(from.lerp(to, 0.5), false, true, false, now + 0.01);
        assert!(t.drag().is_some());
        t.setup_pointer(to, false, false, true, now + 0.02);
        assert!(t.grab.is_none());
    }

    #[test]
    fn drag_swaps_by_sorted_slot_from_the_release_point_or_clicks_as_before() {
        for reduced in [false, true] {
            let mut t = table(reduced);
            // The ace is engine index 1 but rightmost on screen.
            let ace = t.game.players[0].hand[1];
            let five = t.game.players[0].open[0];
            assert_eq!(ace.rank, Rank::Ace);
            let from = vec2(564., 588.);
            let to = vec2(430., 484.);
            let offset = from - t.hand_row(0)[1];
            drag(&mut t, from, to, 1.);
            assert_eq!(t.game.players[0].open[0], ace);
            assert_eq!(t.game.players[0].hand[1], five);
            assert_eq!(t.in_motion(1.03), !reduced);
            if let Some(s) = &t.setup_swap {
                assert_eq!(s.positions(s.began).0, to - offset);
            }
            t.advance_motion(2.);
            let p = t.hand_row(0)[1] + vec2(15., 30.);
            t.setup_pointer(p, true, true, false, 2.);
            t.setup_pointer(p + vec2(2., 2.), false, false, true, 2.1);
            assert_eq!(t.selected, [1]);
            t.setup_pointer(to, true, true, false, 2.2);
            assert_eq!(t.game.players[0].hand[1], ace);
            assert_eq!(t.game.players[0].open[0], five);
        }
    }

    #[test]
    fn rejected_or_lost_drag_leaves_deal_and_selection_intact() {
        let mut t = table(false);
        t.game.set_rules(RuleSet::House);
        t.stacking = true;
        t.selected = vec![1];
        let before = format!("{:?}", t.game);
        let from = vec2(430., 590.);
        for to in [vec2(430., 242.), STOCK, vec2(-5., -20.), vec2(710., 680.)] {
            drag(&mut t, from, to, 1.);
        }
        t.setup_pointer(from, true, true, false, 2.);
        t.setup_pointer(STOCK, false, false, false, 2.1);
        assert!(t.grab.is_none());
        assert_eq!(t.selected, [1]);
        assert_eq!(format!("{:?}", t.game), before);
        t.setup_pointer(from, true, true, false, 3.);
        t.help = true;
        t.setup_pointer(vec2(430., 480.), false, false, true, 3.1);
        assert!(t.grab.is_none());
        t.help = false;
        t.setup_pointer(from, true, true, false, 4.);
        t.start(4.01);
        assert!(t.grab.is_none() && !t.game.setup);
        t.setup_pointer(from, true, true, false, 4.1);
        assert!(t.grab.is_none());
    }

    #[test]
    fn stack_on_opponent_only_under_standard_even_with_single_frame_motion() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            let mut t = table(true);
            t.game.set_rules(rules);
            t.game.players[1].open[0] = Card::new(Rank::Five, Suit::Clubs);
            t.stacking = true;
            t.setup_pointer(vec2(430., 590.), true, true, false, 1.);
            t.setup_pointer(vec2(430., 230.), false, false, true, 1.1);
            assert_eq!(t.game.players[1].open.len(), if rules == RuleSet::House { 3 } else { 4 });
            assert!(t.grab.is_none() && !t.in_motion(1.1));
        }
    }

    #[test]
    fn house_dragging_adjacent_nine_bases_waits_for_a_deliberate_replace_or_cancel() {
        let c = |rank: u8, suit: u8| Card::try_from((rank, suit)).unwrap();
        let mut t = Table::from_seed(0., false, RuleSet::House, DealSize::STANDARD, 4592);
        let points = t.board_row(0, false);
        let source = points[0] + vec2(20., 35.);
        let target = points[1] + vec2(20., 35.);
        let wrong_rank = points[2] + vec2(20., 35.);
        let before = format!("{:?}", t.game);
        let ready = t.bot_prep_end();
        assert!(ready > motion::DEAL_DURATION);
        let prep = (motion::DEAL_DURATION + ready) / 2.;
        assert!(t.bot_prep(prep).is_some());
        t.setup_pointer(source, true, true, false, prep);
        assert!(t.grab.is_none() && !t.frame(Vec2::ZERO, prep).controls.play.enabled);
        assert_eq!(format!("{:?}", t.game), before);
        drag(&mut t, source, wrong_rank, ready + 1.);
        assert!(t.pending_base.is_none());
        assert_eq!(format!("{:?}", t.game), before);
        drag(&mut t, source, target, ready + 2.);
        assert_eq!(t.pending_base_from(), Some(0));
        assert_eq!(format!("{:?}", t.game), before);
        let frame = t.frame(Vec2::ZERO, ready + 2.04);
        assert!(!frame.controls.play.enabled);
        assert!(frame.drag.unwrap().target_area.unwrap().contains(source));
        t.step(Input { confirm: true, ..Input::default() }, ready + 2.1);
        assert!(t.game.setup && t.pending_base.is_some());
        t.step(Input { cancel: true, ..Input::default() }, ready + 2.2);
        assert!(t.pending_base.is_none());
        assert_eq!(format!("{:?}", t.game), before);

        drag(&mut t, source, target, ready + 3.);
        let hand = t.game.players[0].hand.iter().position(|&card| card == c(7, 0)).unwrap();
        let drawn = *t.game.stock.last().unwrap();
        let card = t.hand_row(0)[hand] + vec2(20., 35.);
        t.pending_base_pointer(card, true, true, false, ready + 3.1);
        t.pending_base_pointer(target, false, false, true, ready + 3.2);
        assert!(t.pending_base.is_some()); // wrong destination for the filler
        assert_eq!(format!("{:?}", t.game), before);
        t.pending_base_pointer(card, true, true, false, ready + 3.3);
        t.pending_base_pointer(source, false, false, true, ready + 3.4);
        assert!(t.pending_base.is_none());
        assert_eq!(t.game.players[0].open, [c(7, 0), c(9, 1), c(9, 3), c(13, 0)]);
        assert_eq!(t.game.stock.len(), 33);
        assert_eq!(t.game.players[0].hand.len(), 3);
        assert_eq!(t.game.players[0].hand.last(), Some(&drawn));
        assert_eq!(t.setup_open_moves.len(), 2);
        assert_eq!(t.refills.len(), 1);
        assert_eq!(t.visible_stock(), 34);
        assert_eq!(t.visible_hand(0), 2);
        let placement_frame = t.frame(Vec2::ZERO, ready + 3.5);
        assert_eq!(placement_frame.flights.len(), 2); // the two cards being placed
        assert!(placement_frame.flights.iter().all(|flight| flight.face != Some(drawn)));
        t.advance_motion(ready + 3.9);
        assert_eq!(t.frame(Vec2::ZERO, ready + 3.9).flights[0].at, STOCK);
        assert_eq!(t.refills[0].1.face, Some(drawn));
        assert_eq!(t.visible_stock(), 33);
        assert_eq!(t.visible_hand(0), 2);
        t.start(ready + 4.);
        assert!(t.game.setup); // do not interrupt the refill animation
        t.advance_motion(ready + 4.3);
        assert_eq!(t.visible_hand(0), 3);
        assert!(t.refills.is_empty());
        t.start(ready + 4.4);
        assert!(!t.game.setup);
        assert_eq!(t.game.players[0].open, [c(7, 0), c(9, 1), c(13, 0)]);
        assert!(t.game.players[0].hand.contains(&c(9, 3)));
        assert_eq!(t.game.players[0].hand.len(), 4);
        assert_eq!(t.game.stock.len(), 33);
    }

    #[test]
    fn house_base_merge_click_replacement_refills_with_reduced_motion() {
        let mut t = Table::from_seed(0., true, RuleSet::House, DealSize::STANDARD, 4592);
        let points = t.board_row(0, false);
        let source = points[0] + vec2(20., 35.);
        let target = points[1] + vec2(20., 35.);
        let drawn = *t.game.stock.last().unwrap();
        t.step(Input { pointer: source, click: true, down: true, ..Input::default() }, 1.);
        t.step(Input { pointer: target, release: true, ..Input::default() }, 1.1);
        assert!(t.pending_base.is_some());
        assert_eq!(t.visible_stock(), 34);
        let hand_index = t.display_order(0, Zone::Hand)[0];
        let hand_card = t.game.players[0].hand[hand_index];
        let pointer = t.hand_row(0)[hand_index] + vec2(20., 35.);
        t.step(Input { pointer, click: true, down: true, ..Input::default() }, 1.2);
        t.step(Input { pointer, release: true, ..Input::default() }, 1.3);
        assert!(t.pending_base.is_none());
        assert_eq!(t.game.players[0].open[0], hand_card);
        assert_eq!(t.game.players[0].hand.last(), Some(&drawn));
        assert_eq!(t.visible_hand(0), 3);
        assert_eq!(t.visible_stock(), 33);
        assert!(!t.in_motion(1.3));
    }

    #[test]
    fn house_drag_moves_top_extra_then_returns_it_without_drawing() {
        for reduced in [false, true] {
            let mut t = table(reduced);
            t.game.set_rules(RuleSet::House);
            let base = t.game.players[0].open.clone();
            let extra = t.game.players[0].hand[0];
            let release = vec2(430., 480.);
            let from = vec2(430., 590.);
            let offset = from - t.hand_row(0)[0];
            drag(&mut t, from, release, 1.);
            assert_eq!(t.game.players[0].open[1], extra);
            assert_eq!(t.game.stock.len(), 33);
            if !reduced {
                assert_eq!(t.flight.as_ref().unwrap().from, release - offset);
                assert_eq!(t.refills.len(), 1);
            }
            t.advance_motion(1.5);
            t.advance_motion(2.);
            t.stacking = false; // Extras can also be moved in swap mode.
            assert!(t.grab_at(vec2(390., 472.)).is_none());
            let left = vec2(439., 480.);
            drag(&mut t, left, vec2(513., 480.), 2.); // mismatched nine
            assert_eq!(t.game.players[0].open[1], extra);
            drag(&mut t, left, vec2(587., 480.), 2.1);
            assert_eq!(t.game.players[0].open[3], extra);
            assert_eq!(t.game.players[0].hand.len(), 3);
            assert!(t.refills.is_empty());
            t.advance_motion(3.);
            drag(&mut t, vec2(587., 480.), vec2(500., 597.), 3.);
            assert_eq!(t.game.players[0].open, base);
            assert_eq!(t.game.players[0].hand[3], extra);
            if !reduced {
                assert_eq!(t.visible_hand(0), 3);
                assert_eq!(t.setup_returns[0].to, t.hand_row(0)[3]);
            }
            t.advance_motion(3.5);
            assert_eq!(t.visible_hand(0), 4);
            assert_eq!(t.game.stock.len(), 33);
            assert!(t.refills.is_empty());
        }
    }

    // Two matching fives in hand and stock, with separated five piles.
    fn double_stack(t: &mut Table) -> (Vec<Card>, Vec<Card>) {
        t.game.set_rules(RuleSet::House);
        let bases = t.game.players[0].open.clone();
        let five = t.game.players[0].hand[0];
        let other_five = *t.game.stock.last().unwrap();
        drag(t, t.hand_row(0)[0] + vec2(15., 30.), vec2(426., 480.), 1.);
        t.advance_motion(1.5);
        t.advance_motion(2.);
        let from = t.hand_row(0)[2] + vec2(15., 30.);
        // Grab the exposed base edge; the matching card goes onto the top.
        drag(t, from, vec2(390., 480.), 2.1);
        t.advance_motion(2.6);
        t.advance_motion(3.);
        assert_eq!(t.game.players[0].open.as_slice(),
            [bases[0], five, other_five, bases[1], bases[2]]);
        (bases, vec![five, other_five])
    }

    #[test]
    fn drag_nonmatching_card_replaces_entire_pile_and_returns_every_old_face() {
        for reduced in [false, true] {
            let mut t = table(reduced);
            t.stacking = true; // drag still replaces a mismatch in click-stack mode
            let (mut bases, extras) = double_stack(&mut t);
            let stock = t.game.stock.clone();
            let ace = t.game.players[0].hand[0];
            assert_eq!(ace.rank, Rank::Ace);
            let target = t.board_row(0, false)[2] + vec2(22., 38.);
            let from = t.hand_row(0)[0] + vec2(22., 38.);
            let old_base = bases[0];
            bases[0] = ace;
            drag(&mut t, from, target, 4.);
            assert_eq!(t.game.players[0].open, bases);
            assert_eq!(t.game.stock, stock);
            assert_eq!(&t.game.players[0].hand[2..], &[old_base, extras[0], extras[1]]);
            assert_eq!(t.visible_hand(0), if reduced { 5 } else { 2 });
            if !reduced {
                assert_eq!(t.setup_open_moves[0].face, Some(ace));
                assert_eq!(t.setup_returns.iter().map(|f| f.face.unwrap()).collect::<Vec<_>>(),
                    [old_base, extras[0], extras[1]]);
            }
            t.advance_motion(4.5);
            assert!(t.setup_returns.is_empty() && t.setup_open_moves.is_empty());
            assert_eq!(t.visible_hand(0), 5);
        }
    }

    #[test]
    fn exposed_lower_extra_grabs_all_cards_above_and_can_move_or_return_them() {
        for reduced in [false, true] {
            let mut t = table(reduced);
            let (bases, extras) = double_stack(&mut t);
            let stock = t.game.stock.clone();
            let old = t.board_row(0, false);
            let from = old[1] + vec2(12., 37.);
            let to = old[4] + vec2(43., 37.);
            // Start on a strip not covered by the top card.
            let g = t.grab_at(from).unwrap();
            assert!(g.hides(0, Zone::Open, 1) && g.hides(0, Zone::Open, 2));
            assert!(!g.hides(0, Zone::Open, 0) && !g.hides(0, Zone::Open, 3));
            assert!(!g.allows(&t, 0, 0) && !g.allows(&t, 0, 3) && g.allows(&t, 0, 4));
            drag(&mut t, from, to, 4.);
            assert_eq!(t.game.players[0].open, [bases[0], bases[1], bases[2], extras[0], extras[1]]);
            if !reduced {
                assert_eq!(t.setup_open_moves.len(), 2);
                assert_eq!(t.setup_open_moves[1].from - t.setup_open_moves[0].from, vec2(25., 0.));
            }
            t.advance_motion(4.5);
            let from = t.board_row(0, false)[3] + vec2(12., 37.);
            drag(&mut t, from, vec2(500., 590.), 5.);
            assert_eq!(t.game.players[0].open, bases);
            assert_eq!(&t.game.players[0].hand[3..], extras.as_slice());
            assert_eq!(t.game.stock, stock);
            assert_eq!(t.visible_hand(0), if reduced { 5 } else { 3 });
            t.advance_motion(5.5);
            assert_eq!(t.visible_hand(0), 5);
        }
    }

    #[test]
    fn house_clicks_share_drag_rules_without_switching_modes() {
        let mut t = table(true);
        assert!(t.game.set_rules(RuleSet::House));
        assert!(!t.can_change_mode() && !t.stacking);
        let point = t.hand_row(0)[0] + vec2(16., 40.);
        t.setup_pointer(point, true, true, false, 1.);
        t.setup_pointer(point, false, false, true, 1.1);
        assert_eq!(t.selected, [0]);
        t.setup_pointer(vec2(426., 480.), true, true, false, 1.2);
        t.setup_pointer(vec2(426., 480.), false, false, true, 1.3);
        assert_eq!((t.game.players[0].open.len(), t.game.stock.len()), (4, 33));
        let ace = t.game.players[0].hand.iter().position(|c| c.rank == Rank::Ace).unwrap();
        let point = t.hand_row(0)[ace] + vec2(16., 40.);
        t.setup_pointer(point, true, true, false, 2.);
        t.setup_pointer(point, false, false, true, 2.1);
        let extra = t.board_row(0, false)[1] + vec2(38., 40.);
        t.setup_pointer(extra, true, true, false, 2.2);
        t.setup_pointer(extra, false, false, true, 2.3);
        assert_eq!((t.game.players[0].open.len(), t.game.stock.len()), (3, 33));
        assert_eq!(t.game.players[0].open[0].rank, Rank::Ace);
        assert_eq!(t.game.players[0].hand.len(), 4);
    }
}
