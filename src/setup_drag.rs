//! Pregame pointer capture. Only a completed, legal drop may change the deal.
use super::*;

pub(super) const START_HOUSE: &str = "Drag cards to arrange them or use Auto draw.";
pub(super) const START_STANDARD: &str = "Match either side to stack. Swap different ranks on your side.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Hand(usize),
    Board(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Open(usize, usize),
    Empty(usize),
    Hand,
}

#[derive(Clone, Copy)]
pub(super) struct Grab {
    source: Source,
    face: Card,
    pressed: Vec2,
    offset: Vec2,
    dragging: bool,
}

impl Grab {
    pub(super) fn hides(self, who: usize, zone: Zone, i: usize) -> bool {
        who == 0
            && match self.source {
                Source::Hand(h) => zone == Zone::Hand && h == i,
                Source::Board(o) => zone == Zone::Open && o == i,
            }
    }

    pub(super) fn allows(self, t: &Table, who: usize, i: usize) -> bool {
        match self.source {
            Source::Hand(h) => t.hand_drop(h, who, i).is_some(),
            Source::Board(o) => who == 0 && t.game.setup_slot(o) != t.game.setup_slot(i),
        }
    }

    fn target(self, t: &Table, m: Vec2) -> Option<Target> {
        if matches!(self.source, Source::Board(_)) && layout::return_area().contains(m) {
            return Some(Target::Hand);
        }
        if let Some(slot) = t.empty_at(m) {
            return Some(Target::Empty(slot));
        }
        for who in 0..2 {
            if let Some(i) = at_point(&t.board_row(who, false), m) {
                return self.allows(t, who, i).then_some(Target::Open(who, i));
            }
        }
        None
    }

    pub(super) fn preview(self, _: &Table, m: Vec2) -> view::DragView {
        view::DragView {
            target_area: matches!(self.source, Source::Board(_)).then(layout::return_area),
            cards: vec![(m - self.offset, Some(self.face))],
        }
    }

    pub(super) fn hint(self, t: &Table) -> &'static str {
        match self.source {
            Source::Board(_) => "Match to stack, replace another pile or return to hand.",
            Source::Hand(_) if t.game.rules() == RuleSet::House => "Matching rank stacks. A different rank replaces the pile.",
            Source::Hand(_) if !t.game.can_swap_open(0) => "Drop on a matching face-up card to stack.",
            Source::Hand(_) => "Match either side to stack. Swap different ranks on your side.",
        }
    }
}

enum HandDrop {
    Stack(usize),
    Swap,
    Replace,
}

impl Table {
    pub(super) fn drag(&self) -> Option<Grab> {
        self.grab.filter(|g| g.dragging)
    }

    fn grab_at(&self, m: Vec2) -> Option<Grab> {
        let p = &self.game.players[0];
        let (source, face, pos) = if let Some(i) = self.own_card_at(Zone::Hand, m) {
            let lift = if self.selected.contains(&i) { layout::lift() } else { 0. };
            (Source::Hand(i), p.hand[i], self.hand_row(0)[i] - vec2(0., lift))
        } else {
            let row = self.board_row(0, false);
            let i = at_point(&row, m)?;
            self.game.setup_slot(i)?;
            (Source::Board(i), p.open[i], row[i])
        };
        Some(Grab { source, face, pressed: m, offset: m - pos, dragging: false })
    }

    pub(super) fn vacancies(&self) -> impl Iterator<Item = (usize, Vec2)> + '_ {
        self.board_row(0, true).into_iter().enumerate().filter(|(i, _)| self.game.setup_empty(*i))
    }

    fn empty_at(&self, m: Vec2) -> Option<usize> {
        self.vacancies().find(|(_, pos)| box_rect(*pos).contains(m)).map(|(i, _)| i)
    }

    pub(super) fn auto_draw(&mut self, now: f64) {
        if !self.game.setup || self.game.rules() != RuleSet::House {
            return;
        }
        self.selected.clear();
        self.auto_draw_run = Some((palace::AutoDraw::default(), self.game.stock.len()));
        self.advance_auto_draw(now);
    }

    // Use the ordinary manual animations. Wait for every stock refill
    // before consulting the next hand, even on a slow frame.
    pub(super) fn advance_auto_draw(&mut self, now: f64) {
        use palace::SetupStep;
        let Some((mut run, stock)) = self.auto_draw_run.take() else {
            return;
        };
        while let Some(step) = run.next_step(&self.game) {
            let label = match step {
                SetupStep::Fill { hand, slot } => {
                    self.fill_slot(hand, slot, self.hand_row(0)[hand], now);
                    "Filling an empty slot…"
                }
                SetupStep::Swap { hand, open } => {
                    self.selected = vec![hand];
                    self.swap(open, now);
                    "Swapping cards…"
                }
                SetupStep::Stack { hand, seat, open } => {
                    self.selected = vec![hand];
                    self.stack(seat, open, now);
                    "Stacking matching cards…"
                }
                SetupStep::Return { open } => {
                    self.move_board_card(open, None, self.board_row(0, false)[open], now);
                    "Returning cards to your hand…"
                }
            };
            if !self.reduced_motion {
                self.message = label.into();
                self.auto_draw_run = Some((run, stock));
                return;
            }
        }
        let count = stock - self.game.stock.len();
        self.message = format!("Cards drawn: {count}. Fill all empty slots to start.");
    }

    fn fill_slot(&mut self, hand: usize, slot: usize, from: Vec2, now: f64) {
        let before = self.before_counting_motion();
        let stock = self.game.stock.len();
        let face = self.game.players[0].hand[hand];
        if !self.game.fill_setup_slot(hand, slot) {
            return;
        }
        self.selected.clear();
        if !self.reduced_motion {
            self.counting_motion = before;
            let i = self.game.players[0].open.iter().position(|&c| c == face).unwrap();
            self.setup_open_moves.push(setup_flight(from, self.board_row(0, false)[i], face, now));
        }
        self.queue_refills(0, stock);
        self.placement_message();
    }

    fn placement_message(&mut self) {
        self.message = if self.game.setup_ready() { "Ready to start." } else { "Fill all empty slots to start." }.into();
    }

    fn hand_drop(&self, hand: usize, who: usize, open: usize) -> Option<HandDrop> {
        if self.game.rules() == RuleSet::House {
            if who != 0 {
                return None;
            }
            if self.game.can_stack_open(hand, who, open) {
                return self.game.setup_pile_range(open).map(|p| HandDrop::Stack(p.end - 1));
            }
            if self.game.can_replace_setup_pile(hand, open) {
                return Some(if self.game.can_swap_open(open) { HandDrop::Swap } else { HandDrop::Replace });
            }
            return None;
        }
        if self.game.can_stack_open(hand, who, open) {
            Some(HandDrop::Stack(open))
        } else {
            (who == 0 && self.game.can_swap_open(open)).then_some(HandDrop::Swap)
        }
    }

    pub(super) fn allows_hand_drop(&self, hand: usize, who: usize, open: usize) -> bool {
        self.hand_drop(hand, who, open).is_some()
    }

    /// The face-up card waiting for a hand card. Any change to it ends the wait.
    pub(super) fn picked_open(&self) -> Option<usize> {
        let (i, card) = self.picked_open?;
        (self.game.setup && self.selected.is_empty() && self.game.players[0].open.get(i) == Some(&card)).then_some(i)
    }

    /// What a tap on this card would do with the card chosen before it.
    pub(super) fn setup_offer(&self, who: usize, zone: Zone, i: usize) -> Option<&'static str> {
        let (hand, seat, open) = match (zone, self.selected.first(), self.picked_open()) {
            (Zone::Open, Some(&hand), _) => (hand, who, i),
            (Zone::Hand, None, Some(open)) if who == 0 => (i, 0, open),
            _ => return None,
        };
        self.hand_drop(hand, seat, open).map(|drop| match drop {
            HandDrop::Stack(_) => "Stack",
            HandDrop::Swap => "Swap",
            HandDrop::Replace => "Replace",
        })
    }

    /// Step by step help for taps. None keeps the latest message.
    pub(super) fn setup_prompt(&self) -> Option<&'static str> {
        if !self.game.setup {
            return None;
        }
        let row = |zone, who: usize, len| (0..len).any(|i| self.setup_offer(who, zone, i).is_some());
        let players = &self.game.players;
        if !self.selected.is_empty() {
            let offered = (0..2).any(|who| row(Zone::Open, who, players[who].open.len()));
            return Some(if offered || self.game.rules() == RuleSet::House {
                "Now tap the table card to change."
            } else {
                "No table card matches. Swaps ended when you stacked."
            });
        }
        if self.picked_open().is_some() {
            return Some("Now tap the hand card to put there.");
        }
        match self.message.as_str() {
            START_STANDARD => Some("Tap a hand card, then one of your table cards to swap them."),
            START_HOUSE => Some("Tap a hand card, then one of your table cards to swap them. Or use Auto draw."),
            _ => None,
        }
    }

    /// Without a chosen hand card, a tap chooses the face-up card first.
    fn pick_open(&mut self, i: usize) {
        if self.picked_open() == Some(i) {
            self.picked_open = None;
        } else if (0..self.game.players[0].hand.len()).any(|hand| self.allows_hand_drop(hand, 0, i)) {
            self.picked_open = Some((i, self.game.players[0].open[i]));
        } else {
            self.picked_open = None;
            self.message = "None of your hand cards can go there now.".into();
        }
    }

    fn tap_hand(&mut self, i: usize, now: f64) {
        let open = self.picked_open().filter(|&open| self.allows_hand_drop(i, 0, open));
        self.picked_open = None;
        match open {
            Some(open) => self.apply_hand_drop(i, 0, open, Some(self.hand_row(0)[i]), now),
            None => self.choose(i),
        }
    }

    fn click_open(&mut self, i: usize, now: f64) {
        if let Some(&hand) = self.selected.first() {
            self.apply_hand_drop(hand, 0, i, None, now);
        } else if self.tap_lifts {
            self.pick_open(i);
        } else {
            self.message = "Drag a card or select a hand card first.".into();
        }
    }

    fn apply_hand_drop(&mut self, hand: usize, who: usize, open: usize, release: Option<Vec2>, now: f64) {
        match self.hand_drop(hand, who, open) {
            Some(HandDrop::Stack(top)) => {
                self.selected = vec![hand];
                self.stack(who, top, now);
                if let (Some(at), Some(f)) = (release, &mut self.flight) {
                    f.from = at;
                }
            }
            Some(HandDrop::Swap) => {
                self.selected = vec![hand];
                self.swap(open, now);
                if let (Some(at), Some(s)) = (release, &mut self.setup_swap) {
                    s.released_at = Some(at);
                }
            }
            Some(HandDrop::Replace) => {
                let from = release.unwrap_or_else(|| self.hand_row(0)[hand] - vec2(0., layout::lift()));
                let face = self.game.players[0].hand[hand];
                self.replace_pile(hand, open, face, from, now);
            }
            None => {
                self.message = "That pile cannot accept this card right now.".into();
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
                if let Some(slot) = self.empty_at(m) {
                    if let Some(&h) = self.selected.first() {
                        self.fill_slot(h, slot, self.hand_row(0)[h], now);
                    }
                } else if let Some(i) = at_point(&self.board_row(0, false), m) {
                    self.click_open(i, now);
                } else if self.game.rules() == RuleSet::Standard {
                    if let Some(i) = at_point(&self.board_row(1, false), m) {
                        self.stack(1, i, now);
                    }
                }
                return;
            }
        }
        let Some(mut grab) = self.grab.take() else {
            return;
        };
        grab.dragging |= m.distance(grab.pressed) >= self.drag_threshold();
        if release {
            if !grab.dragging {
                match grab.source {
                    Source::Hand(i) => self.tap_hand(i, now),
                    Source::Board(i) => self.click_open(i, now),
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
            (Source::Hand(i), Target::Empty(slot)) => self.fill_slot(i, slot, from, now),
            (Source::Board(i), target) => {
                let slot = match target {
                    Target::Open(0, j) => self.game.setup_slot(j),
                    Target::Empty(j) => Some(j),
                    Target::Hand => None,
                    _ => return,
                };
                self.move_board_card(i, slot, from, now);
            }
            _ => {}
        }
    }

    fn replace_pile(&mut self, hand: usize, open: usize, face: Card, from: Vec2, now: f64) {
        let before = self.before_counting_motion();
        let old_open = self.game.players[0].open.clone();
        let origins = self.board_row(0, false);
        let Some(pile) = self.game.setup_pile_range(open) else {
            return;
        };
        let base = pile.start;
        let end = pile.end;
        if !self.game.replace_setup_pile(hand, open) {
            return;
        }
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

    fn move_board_card(&mut self, i: usize, slot: Option<usize>, from: Vec2, now: f64) {
        let before = self.before_counting_motion();
        let old = self.game.players[0].open.clone();
        let origins = self.board_row(0, false);
        let hand_len = self.game.players[0].hand.len();
        if !self.game.move_setup_card(i, slot) {
            return;
        }
        self.selected.clear();
        if !self.reduced_motion {
            self.counting_motion = before;
            let p = &self.game.players[0];
            let points = self.hand_row(0);
            for (j, &face) in p.hand.iter().enumerate().skip(hand_len) {
                let origin = if face == old[i] { from } else { origins[old.iter().position(|&c| c == face).unwrap()] };
                self.setup_returns.push(setup_flight(origin, points[j], face, now));
            }
            if let Some(j) = p.open.iter().position(|&c| c == old[i]) {
                self.setup_open_moves.push(setup_flight(from, self.board_row(0, false)[j], old[i], now));
            }
        }
        self.placement_message();
    }
}

fn setup_flight(from: Vec2, to: Vec2, face: Card, began: f64) -> Flight {
    Flight {
        from,
        to,
        face: Some(face),
        began,
        duration: 0.42,
        flip: false,
        prior_pile: None,
        leading: Vec::new(),
        pickup: None,
        reveal_portion: 1.,
    }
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
    fn standard_equal_bases_keep_distinct_click_targets_after_two_stacks() {
        let mut t = table(true);
        let mut fives = Card::deck().filter(|c| c.rank == Rank::Five);
        let player = &mut t.game.players[0];
        player.open[0] = fives.next().unwrap();
        player.open[1] = fives.next().unwrap();
        player.hand[0] = fives.next().unwrap();
        player.hand[1] = fives.next().unwrap();
        for i in 0..2 {
            t.selected = vec![0];
            let at = t.board_row(0, false)[1 + i] + vec2(12., 25.);
            t.setup_pointer(at, true, true, false, 1. + i as f64);
        }
        let open = t.board_row(0, false);
        let backs = t.board_row(0, true);
        assert_eq!(open.len(), 5);
        assert_eq!(open[0].x, backs[0].x);
        assert_eq!(open[1].x, backs[1].x);
        assert_eq!(open[3].x, backs[1].x + 50.);
        assert_eq!(open[4].x, backs[2].x);
        for (i, p) in open.iter().enumerate() {
            assert_eq!(at_point(&open, *p + vec2(12., 25.)), Some(i));
        }
    }

    #[test]
    fn standard_rejects_an_opponent_swap_and_own_swaps_after_stacking() {
        let mut t = table(true);
        for who in [1, 0] {
            if who == 0 {
                t.selected = vec![0];
                t.stack(0, 0, 1.);
                assert!(!t.game.can_swap_open(0));
            }
            let target = t.game.players[who].open[0];
            let h = t.game.players[0].hand.iter().position(|card| card.rank != target.rank).unwrap();
            let from = t.hand_row(0)[h] + vec2(12., 25.);
            let to = t.board_row(who, false)[0] + vec2(12., 25.);
            let before = format!("{:?}", t.game);
            drag(&mut t, from, to, 2.);
            t.selected = vec![h];
            t.setup_pointer(to, true, true, false, 3.);
            assert_eq!(format!("{:?}", t.game), before);
        }
    }

    #[test]
    fn standard_matches_stack_and_refill_without_a_mode_switch() {
        for who in 0..2 {
            let mut t = table(true);
            let stock = t.game.stock.len();
            assert!(!t.allows_hand_drop(1, 1, 0) || t.game.can_stack_open(1, 1, 0));
            assert!(t.allows_hand_drop(1, 0, 0));
            if who == 1 {
                t.game.players[1].open[0] = Card::new(Rank::Five, Suit::Clubs);
            }
            t.selected = vec![0];
            let at = t.board_row(who, false)[0] + vec2(15., 25.);
            t.setup_pointer(at, true, true, false, 1.);
            assert_eq!(t.game.stock.len(), stock - 1);
            assert_eq!(t.game.players[0].hand.len(), 3);
            assert!(!t.game.can_swap_open(0));
            assert!(!t.allows_hand_drop(0, 0, 0) || t.game.can_stack_open(0, 0, 0));
            let open = t.board_row(who, false);
            let backs = t.board_row(who, true);
            assert_eq!(open.len(), 4);
            assert_eq!(backs.len(), 3);
            assert_eq!(open[1].x - open[0].x, 25.);
            for (slot, i) in [0, 2, 3].into_iter().enumerate() {
                assert_eq!(open[i].x, backs[slot].x);
            }
            t.start(2.);
            assert_eq!(t.board_row(who, false), open);
            t.game.players[who].open.remove(0);
            assert_eq!(t.board_row(who, false)[0].x, t.board_row(who, true)[0].x);
        }
    }

    #[test]
    fn stack_on_opponent_only_under_standard_even_with_single_frame_motion() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            let mut t = table(true);
            t.game.set_rules(rules);
            t.game.players[1].open[0] = Card::new(Rank::Five, Suit::Clubs);
            t.setup_pointer(vec2(430., 590.), true, true, false, 1.);
            t.setup_pointer(vec2(430., 230.), false, false, true, 1.1);
            assert_eq!(t.game.players[1].open.len(), if rules == RuleSet::House { 3 } else { 4 });
            assert!(t.grab.is_none() && !t.in_motion(1.1));
        }
    }

    #[test]
    fn house_merge_leaves_a_slot_until_refilled() {
        let mut t = table(true);
        t.game.set_rules(RuleSet::House);
        let points = t.board_row(0, false);
        let offset = vec2(10., 25.);
        drag(&mut t, points[0] + offset, points[2] + offset, 1.);
        assert!(t.game.setup_empty(0));
        t.start(2.);
        assert!(t.game.setup);
        let from = t.hand_row(0)[0] + offset;
        let to = t.vacancies().next().unwrap().1 + offset;
        drag(&mut t, from, to, 3.);
        assert!(t.game.setup_ready());
        assert_eq!(t.game.stock.len(), 33);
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
            assert!(t.grab_at(vec2(390., 472.)).is_some());
            let left = vec2(439., 480.);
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
        assert_eq!(t.game.players[0].open.as_slice(), [bases[0], five, other_five, bases[1], bases[2]]);
        (bases, vec![five, other_five])
    }

    #[test]
    fn drag_nonmatching_card_replaces_entire_pile_and_returns_every_old_face() {
        for reduced in [false, true] {
            let mut t = table(reduced);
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
                assert_eq!(t.setup_returns.iter().map(|f| f.face.unwrap()).collect::<Vec<_>>(), [old_base, extras[0], extras[1]]);
            }
            t.advance_motion(4.5);
            assert!(t.setup_returns.is_empty() && t.setup_open_moves.is_empty());
            assert_eq!(t.visible_hand(0), 5);
        }
    }

    #[test]
    fn exposed_lower_extra_moves_alone_and_replaces_a_different_rank() {
        let mut t = table(true);
        let (bases, extras) = double_stack(&mut t);
        let old = t.board_row(0, false);
        drag(&mut t, old[1] + vec2(10., 30.), old[3] + vec2(10., 30.), 4.);
        assert_eq!(t.game.players[0].open, [bases[0], extras[1], extras[0], bases[2]]);
        assert_eq!(t.game.players[0].hand.last(), Some(&bases[1]));
        assert!(t.game.setup_ready());
    }

    #[test]
    fn house_clicks_share_drag_rules_without_switching_modes() {
        let mut t = table(true);
        assert!(t.game.set_rules(RuleSet::House));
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
