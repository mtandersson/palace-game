//! Desktop session and action sequencing. The rule engine owns legality.
//! Only step and the public frame projection cross the desktop boundary.
mod bot_setup;
mod hard_prep;
pub(crate) mod new_game;
#[path = "outcome.rs"]
mod outcome;
#[path = "setup_drag.rs"]
mod setup_drag;
pub(crate) use new_game::{Difficulty, NewGame};
pub(crate) use sheet::Sheet;
mod input;
mod play_drag;
pub(crate) mod sheet;
mod tooltip;
pub(crate) mod view;

use crate::{box_rect, ease, layout, motion};
#[cfg(test)]
use crate::{CW, PILE, STOCK};
pub(crate) use input::Input;
use macroquad::prelude::{vec2, Rect, Vec2};
use palace::bot::{Action, BotTurnError};
use palace::counting::CardKnowledge;
use palace::hard_bot::{EndgameScore, HardBot, HardSetupTrace};
use palace::{Card, DealSize, Game, RuleSet, Zone};
#[cfg(test)]
use palace::{Rank, Suit};
use std::collections::VecDeque;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_arch = "wasm32")]
fn seed() -> u64 {
    #[link(wasm_import_module = "env")]
    extern "C" {
        fn palace_random() -> u32;
    }
    // SAFETY: the loader supplies independent random words.
    unsafe { (u64::from(palace_random()) << 32) | u64::from(palace_random()) }
}
#[cfg(not(target_arch = "wasm32"))]
fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(2026, |d| d.as_nanos() as u64)
}

/// Hand and face-up rows share this spacing, so equal-length rows share columns.
#[cfg(test)]
const HAND_STEP: f32 = 74.;

#[cfg(test)]
fn row(len: usize, center: f32, y: f32, max_width: f32, normal_step: f32) -> Vec<Vec2> {
    layout::row(CW, len, center, y, max_width, normal_step)
}

fn compact_card(value: Card) -> String {
    value.to_string()
}

/// Names every card of a public play, and the card it was played on, so a
/// group or straight is not mistaken for its top card alone.
fn describe_play(cards: &[Card], on: Option<Card>) -> String {
    let what = tooltip::play_summary(cards);
    match on {
        Some(top) => format!("{what} on {}", compact_card(top)),
        None => what,
    }
}

struct Flight {
    from: Vec2,
    to: Vec2,
    face: Option<Card>,
    began: f64,
    duration: f64,
    flip: bool,
    prior_pile: Option<(usize, Option<Card>)>,
    // Public leading cards. This flight itself always carries the actual top.
    leading: Vec<(Vec2, Card)>,
    pickup: Option<motion::Pickup>,
    reveal_portion: f32,
}

impl Flight {
    fn progress(&self, now: f64) -> f32 {
        ((now - self.began) / self.duration).clamp(0., 1.) as f32
    }

    fn pickup_at(&self, now: f64) -> Option<(Vec2, &motion::Pickup)> {
        let pickup = self.pickup.as_ref()?;
        pickup.position(self.progress(now)).map(|at| (at, pickup))
    }

    fn is_revealing(&self, now: f64) -> bool {
        self.flip && self.progress(now) < self.reveal_portion * 0.5
    }
}

#[derive(Default)]
struct CountingFrame {
    // Information already visible before the engine applies an atomic action.
    known_hand: Vec<Card>,
    human_hand_size: usize,
    opponent_hand_size: usize,
    // Pre-play public slots of cards left behind, in post-play display order.
    remaining: Option<(Zone, Vec<Vec2>)>,
    under_open: Vec<Vec2>,
}

// A clear has no remaining engine pile. Retain only its count and public
// top, wait for the landing, then sweep the whole stack out of play.
struct PileClear {
    count: usize,
    top: Card,
    began: f64,
}

impl PileClear {
    const HOLD: f64 = 0.17;
    const DURATION: f64 = 0.70;
}

struct SetupSwap {
    began: f64,
    hand: usize,
    open: usize,
    outgoing: Card,
    incoming: Card,
    old_hand: Vec<Vec2>,
    new_hand: Vec<Vec2>,
    open_at: Vec2,
    released_at: Option<Vec2>,
}

impl SetupSwap {
    const DURATION: f64 = 0.45;

    fn progress(&self, now: f64) -> f32 {
        ((now - self.began) / Self::DURATION).clamp(0., 1.) as f32
    }

    fn hides(&self, who: usize, zone: Zone, index: usize) -> bool {
        who == 0 && ((zone == Zone::Hand && index == self.hand) || (zone == Zone::Open && index == self.open))
    }

    fn hand_at(&self, index: usize, now: f64) -> Vec2 {
        self.old_hand[index].lerp(self.new_hand[index], ease(self.progress(now)))
    }

    fn positions(&self, now: f64) -> (Vec2, Vec2) {
        let p = self.progress(now);
        // Opposite arcs make it possible to follow both faces at once.
        let turn = vec2(74. * (p * std::f32::consts::PI).sin(), 0.);
        let outgoing = match self.released_at {
            Some(at) => at.lerp(self.open_at, ease((p * 2.).min(1.))),
            None => (self.old_hand[self.hand] - vec2(0., layout::lift())).lerp(self.open_at, ease(p)) + turn,
        };
        (outgoing, self.open_at.lerp(self.new_hand[self.hand], ease(p)) - turn)
    }
}

pub(crate) struct Table {
    game: Game,
    house_deal_size: DealSize,
    opponent: Difficulty,
    new_game: Option<NewGame>,
    hard: Option<HardBot>,
    standard: Option<palace::hard_bot::StandardBot>,
    hard_setup: Option<HardSetupTrace>,
    selected: Vec<usize>,
    /// A face-up card tapped before the hand card that should take its place.
    picked_open: Option<(usize, Card)>,
    message: String,
    help: bool,
    sheet: Option<Sheet>,
    /// Taps raise cards first, so groups need no second button or key.
    tap_lifts: bool,
    reduced_motion: bool,
    outcome: outcome::Outcome,
    flight: Option<Flight>,
    setup_swap: Option<SetupSwap>,
    auto_draw_run: Option<(palace::AutoDraw, usize)>,
    grab: Option<setup_drag::Grab>,
    play_grab: Option<play_drag::Grab>,
    setup_returns: Vec<Flight>,
    setup_open_moves: Vec<Flight>,
    pile_clear: Option<PileClear>,
    // The rules resolve a move atomically. Stage its actual draws behind the play.
    refills: VecDeque<(usize, Flight)>,
    deal_began: f64,
    bot_prep_skipped: bool,
    bot_ready: f64,
    focus: usize,
    keyboard_nav: bool,
    standard_piles: [Vec<Vec<Card>>; 2],
    autoplay: bool,
    autoplay_at: Option<f64>,
    counting: bool,
    endgame_score: std::cell::RefCell<EndgameScore>,
    counting_motion: CountingFrame,
}

impl Table {
    pub(crate) fn new(now: f64, reduced_motion: bool) -> Self {
        Self::for_deal(now, reduced_motion, RuleSet::Standard, DealSize::STANDARD)
    }

    fn for_deal(now: f64, reduced_motion: bool, rules: RuleSet, house_deal_size: DealSize) -> Self {
        Self::from_seed(now, reduced_motion, rules, house_deal_size, seed())
    }

    fn from_seed(now: f64, reduced_motion: bool, rules: RuleSet, house_deal_size: DealSize, deal_seed: u64) -> Self {
        Self::from_seed_with_opponent(now, reduced_motion, rules, house_deal_size, deal_seed, Difficulty::Easy)
    }

    fn from_seed_with_opponent(
        now: f64,
        reduced_motion: bool,
        rules: RuleSet,
        house_deal_size: DealSize,
        deal_seed: u64,
        difficulty: Difficulty,
    ) -> Self {
        let advanced_deal = if Difficulty::advanced_available(rules, house_deal_size) {
            match difficulty {
                Difficulty::Easy => None,
                Difficulty::Medium => HardBot::deal(deal_seed, house_deal_size),
                Difficulty::Hard => HardBot::deal_search(deal_seed, house_deal_size),
                Difficulty::Neural => HardBot::deal_neural(deal_seed, house_deal_size),
            }
        } else {
            None
        };
        let (game, opponent, hard, hard_setup) = match advanced_deal {
            Some((game, bot, trace)) => (game, difficulty, Some(bot), Some(trace)),
            None => (Game::with_observed_setup(deal_seed, rules, house_deal_size), Difficulty::Easy, None, None),
        };
        let standard = match (rules, difficulty) {
            (RuleSet::Standard, Difficulty::Medium) => Some(palace::hard_bot::StandardBot::medium(deal_seed)),
            (RuleSet::Standard, Difficulty::Neural) => palace::hard_bot::StandardBot::open(deal_seed),
            _ => None,
        };
        let opponent = if standard.is_some() { difficulty } else { opponent };
        let summary = || bot_setup::summary(&game, hard_setup.as_ref());
        let message = reduced_motion.then(summary).flatten().unwrap_or_else(|| match rules {
            RuleSet::House => setup_drag::START_HOUSE.into(),
            RuleSet::Standard => setup_drag::START_STANDARD.into(),
        });
        Self {
            game,
            house_deal_size,
            opponent,
            new_game: None,
            hard,
            standard,
            hard_setup,
            selected: Vec::new(),
            picked_open: None,
            message,
            help: false,
            sheet: None,
            tap_lifts: false,
            reduced_motion,
            outcome: outcome::Outcome::default(),
            flight: None,
            setup_swap: None,
            auto_draw_run: None,
            grab: None,
            play_grab: None,
            setup_returns: Vec::new(),
            setup_open_moves: Vec::new(),
            pile_clear: None,
            refills: VecDeque::new(),
            deal_began: now,
            bot_prep_skipped: reduced_motion,
            bot_ready: now + 0.7,
            focus: 0,
            keyboard_nav: false,
            standard_piles: Default::default(),
            autoplay: false,
            autoplay_at: None,
            counting: false,
            endgame_score: Default::default(),
            counting_motion: CountingFrame::default(),
        }
    }

    /// Lay the table out for this screen. Returns the visible part of it.
    pub(crate) fn fit_layout(&self, screen: Vec2, allow_portrait: bool) -> Rect {
        layout::update(screen, allow_portrait, self.game.deal_size().get(), self.display_order(0, Zone::Hand).len())
    }

    fn redeal_as(&mut self, now: f64, rules: RuleSet) {
        let mut next = Self::for_deal(now, self.reduced_motion, rules, self.house_deal_size);
        next.counting = self.counting;
        if rules == RuleSet::House && (!next.reduced_motion || bot_setup::summary(&next.game, next.hard_setup.as_ref()).is_none()) {
            let n = next.game.deal_size().get();
            next.message = format!("New deal: {n} in hand, {n} face-up and {n} face-down per player.");
        }
        *self = next;
    }

    #[cfg(test)]
    fn redeal(&mut self, now: f64) {
        self.redeal_as(now, self.game.rules());
    }

    fn can_change_rules(&self) -> bool {
        self.new_game.is_none() && self.opponent == Difficulty::Easy && self.auto_draw_run.is_none() && self.game.can_set_rules()
    }

    fn choose_rules(&mut self, rules: RuleSet, now: f64) {
        if !self.can_change_rules() {
            return;
        }
        if rules.deal_size(self.house_deal_size) != self.game.deal_size() {
            self.redeal_as(now, rules);
            return;
        }
        if self.game.set_rules(rules) {
            self.message = match rules {
                RuleSet::Standard => "Take the pile or try the stock only when blocked.",
                RuleSet::House => "Drag a hand card onto a pile, or click both. Match to stack; otherwise replace.",
            }
            .into();
        }
    }

    // Visual slots run left to right. Game actions always use the original
    // indices. Keep equal ranks stable and never sort the opponent's backs.
    fn display_order(&self, who: usize, zone: Zone) -> Vec<usize> {
        let p = &self.game.players[who];
        let count = match zone {
            // A failed blind appends the pile. Do not sort those future arrivals
            // into the visible hand while the card is still turning over.
            Zone::Hand if who == 0 && self.flipping() => self.visible_hand(0),
            Zone::Hand => p.hand.len(),
            Zone::Open => p.open.len(),
            Zone::Hidden => p.hidden.len(),
        };
        let mut order: Vec<_> = (0..count).collect();
        if who == 0 && zone == Zone::Hand {
            order.sort_by_key(|&i| p.hand[i].rank);
        }
        order
    }

    // All row coordinates (including refill destinations) are engine-indexed.
    fn hand_row(&self, who: usize) -> Vec<Vec2> {
        let order = self.display_order(who, Zone::Hand);
        let slots = layout::hand_row(who, order.len());
        let mut points = vec![Vec2::ZERO; order.len()];
        for (i, p) in order.into_iter().zip(slots) {
            points[i] = p;
        }
        points
    }

    fn board_row(&self, who: usize, hidden: bool) -> Vec<Vec2> {
        let player = &self.game.players[who];
        let b = layout::board(who);
        let y = if hidden { b.hidden[who] } else { b.open[who] };
        if self.game.setup && self.game.rules() == RuleSet::House && who == 0 {
            let extras = (0..player.open.len()).filter(|&i| self.game.is_setup_extra(i)).count();
            let n = self.game.deal_size().get();
            let span = (n - 1) as f32 * b.step + extras as f32 * b.extra;
            let scale = ((b.width - b.card) / span.max(1.)).min(1.);
            let mut x = b.center - (b.card + span * scale) / 2.;
            let mut points = Vec::new();
            let mut i = 0;
            for slot in 0..n {
                if hidden {
                    points.push(vec2(x, y));
                }
                if !self.game.setup_empty(slot) {
                    if !hidden {
                        points.push(vec2(x, y));
                    }
                    i += 1;
                    while self.game.is_setup_extra(i) {
                        x += scale * b.extra;
                        if !hidden {
                            points.push(vec2(x, y));
                        }
                        i += 1;
                    }
                }
                x += scale * b.step;
            }
            return points;
        }
        // Keep permanent stacks aligned to the original backs during play,
        // even if two bases shared a rank or the base itself was played.
        if !self.standard_piles[who].is_empty() && !player.open.is_empty() {
            let mut x = 0.;
            let mut points = Vec::new();
            for pile in &self.standard_piles[who] {
                if hidden {
                    points.push(vec2(x, y));
                }
                for (i, _) in pile.iter().filter(|card| player.open.contains(card)).enumerate() {
                    if i > 0 {
                        x += b.extra;
                    }
                    if !hidden {
                        points.push(vec2(x, y));
                    }
                }
                x += b.step;
            }
            let span = x - b.step;
            let scale = ((b.width - b.card) / span.max(1.)).min(1.);
            for point in &mut points {
                point.x = b.center - (b.card + span * scale) / 2. + point.x * scale;
            }
            return points;
        }
        let len = if hidden { player.hidden.len() } else { player.open.len() };
        layout::row(b.card, len, b.center, y, b.width, b.step)
    }

    fn zone_row(&self, who: usize, zone: Zone) -> Vec<Vec2> {
        match zone {
            Zone::Hand => self.hand_row(who),
            Zone::Open => self.board_row(who, false),
            Zone::Hidden => self.board_row(who, true),
        }
    }

    fn in_motion(&self, now: f64) -> bool {
        !self.reduced_motion
            && (now < self.bot_prep_end()
                || self.flight.is_some()
                || self.setup_swap.is_some()
                || !self.setup_returns.is_empty()
                || !self.setup_open_moves.is_empty()
                || self.pile_clear.is_some()
                || !self.refills.is_empty())
    }

    fn queue_pile_clear(&mut self, old_discarded: usize, top: Option<Card>) {
        if self.reduced_motion {
            return;
        }
        // Discard growth distinguishes actual burns from pickups, failed
        // reveals and house-rule variants without duplicating legal rules.
        let count = self.game.discarded_count() - old_discarded;
        if let (true, Some(top)) = (count > 0, top) {
            self.pile_clear = Some(PileClear { count, top, began: 0. });
        }
    }

    fn displayed_pile_at(&self, now: f64) -> (usize, Option<Card>) {
        if self.flight.as_ref().is_some_and(|f| f.pickup_at(now).is_some()) {
            // The one physical pile moves above the table; leave its outline behind.
            return (0, None);
        }
        self.displayed_pile()
    }

    fn displayed_pile(&self) -> (usize, Option<Card>) {
        if let Some(prior) = self.flight.as_ref().and_then(|f| f.prior_pile) {
            return prior;
        }
        if let Some(clear) = &self.pile_clear {
            return (clear.count, Some(clear.top));
        }
        (self.game.pile.len(), self.game.pile.last().copied())
    }

    fn queue_refills(&mut self, seat: usize, old_stock: usize) {
        if self.reduced_motion {
            return;
        }
        // Game::refill appends cards to the hand in draw order. Do not use
        // the number played: a large hand or a short stock draws fewer.
        let count = old_stock - self.game.stock.len();
        if count == 0 {
            return;
        }
        let hand = &self.game.players[seat].hand;
        let points = self.hand_row(seat);
        for i in hand.len() - count..hand.len() {
            self.refills.push_back((
                seat,
                Flight {
                    from: layout::stock(),
                    to: points[i],
                    face: (seat == 0).then(|| hand[i]),
                    began: 0.,
                    duration: 0.32,
                    flip: seat == 0,
                    prior_pile: None,
                    leading: Vec::new(),
                    pickup: None,
                    reveal_portion: 1.,
                },
            ));
        }
    }

    fn hand_after_refill_mask(&self, seat: usize) -> usize {
        self.game.players[seat].hand.len() - self.refills.iter().filter(|(who, _)| *who == seat).count()
    }

    fn flipping(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.flip)
    }

    fn visible_hand(&self, seat: usize) -> usize {
        let arrived = self.hand_after_refill_mask(seat);
        if seat == 0 && !self.setup_returns.is_empty() {
            return arrived - self.setup_returns.len();
        }
        if seat == 1 && self.flight.is_some() {
            // A pickup or failed flip must not enlarge the opponent fan
            // before the cards visibly arrive.
            arrived.min(self.counting_motion.opponent_hand_size)
        } else if seat == 0 && self.flipping() {
            arrived.min(self.counting_motion.human_hand_size)
        } else {
            arrived
        }
    }

    fn visible_opponent_row(&self) -> Vec<Vec2> {
        let count = self.visible_hand(1);
        if count < self.hand_after_refill_mask(1) {
            // Unanimated arrivals must not push the existing cards outward
            // either. Ordinary staged refills keep their final target slots.
            layout::hand_row(1, count)
        } else {
            self.hand_row(1)
        }
    }

    fn moving_refill(&self) -> Option<&Flight> {
        (self.setup_open_moves.is_empty() && self.flight.is_none() && self.pile_clear.is_none())
            .then(|| self.refills.front().map(|(_, f)| f))
            .flatten()
    }

    fn visible_stock(&self) -> usize {
        // Keep queued refills in the rendered stock until their flight begins.
        self.game.stock.len() + self.refills.len() - usize::from(self.moving_refill().is_some())
    }

    fn advance_motion(&mut self, now: f64) {
        let setup_moves_finished = if let Some(first) = self.setup_open_moves.first() {
            if now < first.began + first.duration {
                return;
            }
            self.setup_open_moves.clear();
            true
        } else {
            false
        };
        if let Some(first) = self.setup_returns.first() {
            if now < first.began + first.duration {
                return;
            }
            self.setup_returns.clear();
            self.bot_ready = self.bot_ready.max(now + 0.14);
        }
        if let Some(swap) = &self.setup_swap {
            if now < swap.began + SetupSwap::DURATION {
                return;
            }
            self.setup_swap = None;
        }
        if let Some(f) = &self.flight {
            if now < f.began + f.duration {
                return;
            }
            self.flight = None;
            if let Some(clear) = &mut self.pile_clear {
                clear.began = now;
                return;
            }
        } else if let Some(clear) = &self.pile_clear {
            if now < clear.began + PileClear::DURATION {
                return;
            }
            self.pile_clear = None;
        } else if !setup_moves_finished {
            if let Some((_, f)) = self.refills.front() {
                if now < f.began + f.duration {
                    return;
                }
                self.refills.pop_front();
                if self.refills.is_empty() {
                    self.bot_ready = self.bot_ready.max(now + 0.14);
                }
            }
        }
        // Start on a rendered frame rather than skipping a draw on a slow machine.
        if let Some((_, next)) = self.refills.front_mut() {
            next.began = now;
        }
        if self.auto_draw_run.is_some() && !self.in_motion(now) {
            self.advance_auto_draw(now);
        }
    }

    fn before_counting_motion(&self) -> CountingFrame {
        CountingFrame {
            // Snapshot even when toggled off: the player may enable counting
            // while the animation is already in progress.
            known_hand: if self.reduced_motion {
                Vec::new()
            } else {
                self.game.card_knowledge(0).map_or_else(Vec::new, |view| view.known_opponent_hand)
            },
            human_hand_size: self.game.players[0].hand.len(),
            opponent_hand_size: self.game.players[1].hand.len(),
            ..Default::default()
        }
    }

    fn presented_opponent_hand<'a>(&'a self, now: f64, live: Option<&'a CardKnowledge>) -> &'a [Card] {
        if !self.counting || self.help {
            &[]
        } else if self.in_motion(now) {
            &self.counting_motion.known_hand
        } else {
            live.map_or(&[], |view| view.known_opponent_hand.as_slice())
        }
    }

    fn animate(&mut self, from: Vec2, to: Vec2, face: Option<Card>, flip: bool, now: f64, mut before: CountingFrame) {
        if !self.reduced_motion {
            if !before.known_hand.is_empty() {
                if let Some(after) = self.game.card_knowledge(0) {
                    // A previously known card that has moved to the pile or
                    // cleared cards leaves the hand. Do not copy any new hand
                    // knowledge or odds out of the atomically resolved state.
                    before.known_hand.retain(|c| !after.pile.contains(c) && !after.cleared.contains(c));
                }
            }
            self.counting_motion = before;
            self.flight = Some(Flight {
                from,
                to,
                face,
                began: now,
                duration: 0.29,
                flip,
                prior_pile: None,
                leading: Vec::new(),
                pickup: None,
                reveal_portion: 1.,
            });
        }
    }

    fn start(&mut self, now: f64) {
        if !self.game.setup_ready() || self.in_motion(now) {
            return;
        }
        self.grab = None;
        let old_hand = self.game.players[0].hand.len();
        let open = self.game.players[0].open.clone();
        let origins = self.board_row(0, false);
        self.counting_motion = self.before_counting_motion();
        self.game.start();
        self.selected.clear();
        self.focus = 0;
        self.bot_ready = now + 0.45;
        let hand = &self.game.players[0].hand;
        if !self.reduced_motion && hand.len() > old_hand {
            let points = self.hand_row(0);
            for (index, &card) in hand.iter().enumerate().skip(old_hand) {
                if let Some(slot) = open.iter().position(|&face| face == card) {
                    self.setup_returns.push(Flight {
                        from: origins[slot],
                        to: points[index],
                        face: Some(card),
                        began: now,
                        duration: 0.42,
                        flip: false,
                        prior_pile: None,
                        leading: Vec::new(),
                        pickup: None,
                        reveal_portion: 1.,
                    });
                }
            }
        }
        self.message =
            if hand.len() > old_hand { "Stacked extras back in hand. One face-up card per pile." } else { "The game has begun." }.into();
    }

    fn choose(&mut self, index: usize) {
        if self.game.setup {
            self.selected = if self.selected.as_slice() == [index] { vec![] } else { vec![index] };
            return;
        }
        if !self.game.can_play(index) && !self.game.can_mark_run(&[index]) {
            return;
        }
        if let Some(position) = self.selected.iter().position(|&n| n == index) {
            self.selected.remove(position);
            return;
        }
        let current = &self.game.players[0];
        let cards = match self.game.zone() {
            Zone::Hand => &current.hand,
            Zone::Open => &current.open,
            Zone::Hidden => return,
        };
        let same = self.selected.iter().all(|&n| cards.get(n).map(|c| c.rank) == cards.get(index).map(|c| c.rank));
        if !same && self.game.rules() == RuleSet::Standard {
            self.selected.clear();
        }
        self.selected.push(index);
        if !same && self.game.rules() == RuleSet::House && !self.game.can_mark_run(&self.selected) {
            self.selected.pop();
            self.message = "Mark equal ranks or a straight. No tens or gaps. Esc clears.".into();
        }
    }

    fn swap(&mut self, open: usize, now: f64) {
        if self.in_motion(now) {
            return;
        }
        let Some(&hand) = self.selected.first() else {
            self.message = "Select a card from your hand first.".into();
            return;
        };
        let player = &self.game.players[0];
        let (Some(&outgoing), Some(&incoming)) = (player.hand.get(hand), player.open.get(open)) else {
            return;
        };
        let pending = (!self.reduced_motion).then(|| (self.hand_row(0), self.board_row(0, false)[open], self.before_counting_motion()));
        if self.game.swap_open(hand, open) {
            if let Some((old_hand, open_at, counting)) = pending {
                self.counting_motion = counting;
                self.setup_swap = Some(SetupSwap {
                    began: now,
                    hand,
                    open,
                    outgoing,
                    incoming,
                    old_hand,
                    new_hand: self.hand_row(0),
                    open_at,
                    released_at: None,
                });
            }
            self.selected.clear();
            self.message = "Cards swapped. Swap again or start the game.".into();
        } else if self.game.rules() == RuleSet::House {
            self.message = "Only unstacked cards can be swapped.".into();
        }
    }

    fn stack(&mut self, who: usize, open: usize, now: f64) {
        if self.in_motion(now) {
            return;
        }
        let Some(&hand) = self.selected.first() else {
            self.message = "Select a hand card, then a matching face-up card.".into();
            return;
        };
        let from = self.hand_row(0).get(hand).copied();
        let value = self.game.players[0].hand.get(hand).copied();
        let old_stock = self.game.stock.len();
        let counting = self.before_counting_motion();
        if self.game.stack_open(hand, who, open) {
            if self.game.rules() == RuleSet::Standard {
                let piles = &mut self.standard_piles[who];
                let row = &self.game.players[who].open;
                if piles.is_empty() {
                    *piles = row.iter().enumerate().filter(|(i, _)| *i != open + 1).map(|(_, card)| vec![*card]).collect();
                }
                let pile = piles.iter_mut().find(|pile| pile.contains(&row[open])).unwrap();
                pile.push(row[open + 1]);
            }
            let to = self.board_row(who, false).get(open + 1).copied();
            if let (Some(a), Some(b)) = (from, to) {
                self.animate(a, b, value, false, now, counting);
            }
            self.selected.clear();
            self.queue_refills(0, old_stock);
            self.message = if !self.game.setup_ready() {
                "Fill all empty slots to start."
            } else if self.game.rules() == RuleSet::House {
                "Stack again or start. Extras return to your hand at the start."
            } else {
                "Card stacked. Swapping is now finished."
            }
            .into();
        } else {
            self.message = if self.game.rules() == RuleSet::House {
                "Choose one of your own face-up cards with the same rank."
            } else {
                "The ranks must match to stack a card."
            }
            .into();
        }
    }

    fn has_play(&self) -> bool {
        let p = &self.game.players[self.game.turn];
        let count = match self.game.zone() {
            Zone::Hand => p.hand.len(),
            Zone::Open => p.open.len(),
            Zone::Hidden => p.hidden.len(),
        };
        (0..count).any(|i| self.game.can_play(i))
    }

    fn can_gamble(&self) -> bool {
        self.game.turn == 0 && self.game.can_gamble()
    }

    fn own_card_at(&self, zone: Zone, m: Vec2) -> Option<usize> {
        let mut points = self.zone_row(0, zone);
        for &i in &self.selected {
            if let Some(p) = points.get_mut(i) {
                p.y -= layout::lift();
            }
        }
        // In a crowded hand the rightmost visible card is painted last.
        self.display_order(0, zone).into_iter().rev().find(|&i| box_rect(points[i]).contains(m))
    }

    // Resolve the frontmost target exactly once, in the same order as clicks.
    // In particular, never highlight a legal card under a blocked one.
    fn hovered_card(&self, m: Vec2, now: f64) -> Option<(usize, Zone, usize)> {
        if self.help || self.in_motion(now) || self.game.is_finished() {
            return None;
        }
        if !self.game.setup {
            if self.game.turn != 0 {
                return None;
            }
            let zone = self.game.zone();
            return self.own_card_at(zone, m).map(|i| (0, zone, i));
        }
        if self.drag().is_none() {
            if let Some(i) = self.own_card_at(Zone::Hand, m) {
                return Some((0, Zone::Hand, i));
            }
        }
        for who in 0..2 {
            if let Some(i) = at_point(&self.board_row(who, false), m) {
                return Some((who, Zone::Open, i));
            }
        }
        None
    }

    fn click_in_play(&mut self, m: Vec2, mark: bool, now: f64) {
        if self.help || self.game.setup || self.game.turn != 0 || self.game.is_finished() || self.in_motion(now) {
            return;
        }
        if box_rect(layout::stock()).contains(m) {
            if !mark && self.can_gamble() {
                // A direct stock click explicitly requests a draw, not a marked play.
                self.selected.clear();
                self.play(None, now);
            }
            return;
        }

        let zone = self.game.zone();
        let Some(i) = self.own_card_at(zone, m) else {
            return;
        };
        // In particular, never turn a click on a blocked card into a stock draw.
        if !self.game.can_play(i) && !self.game.can_mark_run(&[i]) {
            return;
        }
        if zone == Zone::Hidden {
            if !mark {
                self.play(Some(i), now);
            }
        } else if mark {
            self.choose(i);
        } else {
            // A plain click includes the last matching card and commits. Clicking
            // an already marked card plays the group without toggling it off.
            let fresh = !self.selected.contains(&i);
            if fresh {
                self.choose(i);
                if !self.selected.contains(&i) {
                    return;
                }
            }
            self.play_from(None, fresh.then_some(i), now);
        }
    }

    /// Raise or lower one card. Another rank starts over instead of refusing,
    /// unless it extends a House straight.
    fn lift_card(&mut self, m: Vec2, now: f64) {
        let zone = self.game.zone();
        if zone == Zone::Hidden {
            self.click_in_play(m, false, now);
            return;
        }
        let Some(i) = self.own_card_at(zone, m) else { return };
        let player = &self.game.players[0];
        let cards = if zone == Zone::Open { &player.open } else { &player.hand };
        if !self.game.can_play(i) && !self.game.can_mark_run(&[i]) {
            self.message = match self.game.pile.last() {
                Some(&top) => format!("{} cannot go on {}.", compact_card(cards[i]), compact_card(top)),
                None => format!("{} cannot be played now.", compact_card(cards[i])),
            };
            self.selected.clear();
            return;
        }
        if !self.selected.contains(&i) && self.selected.iter().any(|&n| cards[n].rank != cards[i].rank) {
            let mut run = self.selected.clone();
            run.push(i);
            if !self.game.can_mark_run(&run) {
                self.selected.clear();
            }
        }
        self.choose(i);
    }

    fn play(&mut self, hidden_index: Option<usize>, now: f64) {
        self.play_from(hidden_index, None, now);
    }

    fn play_from(&mut self, hidden_index: Option<usize>, fresh: Option<usize>, now: f64) {
        if self.game.setup {
            self.start(now);
            return;
        }
        if self.game.pass() {
            self.message = "No legal finish and no pile. You passed.".into();
            self.bot_ready = now + 0.64;
            return;
        }
        let hidden = matches!(self.game.zone(), Zone::Hidden);
        let gambling = self.selected.is_empty() && self.can_gamble();
        let index = hidden_index.unwrap_or(self.focus.min(self.game.players[0].hidden.len().saturating_sub(1)));
        // Ask the engine which physical card lands on top. Runs end on
        // their highest rank, even if it was marked first.
        let from = if gambling {
            layout::stock()
        } else {
            let origin = if hidden {
                index
            } else if let Some(i) = self.game.selected_top(&self.selected) {
                i
            } else {
                if self.game.can_mark_run(&self.selected) {
                    self.message = "Complete the straight: 3 or more consecutive cards, no tens.".into();
                } else if self.game.rules() == RuleSet::House && !self.selected.is_empty() {
                    self.selected.clear();
                    self.message = "You cannot finish on a 2, 10 or ace. Play fewer cards.".into();
                }
                return;
            };
            let Some(point) = self.zone_row(0, self.game.zone()).get(origin).copied() else {
                return;
            };
            // Only already marked cards were lifted in the previous frame.
            if hidden || fresh == Some(origin) {
                point
            } else {
                point - vec2(0., layout::lift())
            }
        };
        let starts = if self.selected.len() > 1 && !self.reduced_motion {
            let points = self.zone_row(0, self.game.zone());
            let player = &self.game.players[0];
            let faces = if self.game.zone() == Zone::Open { &player.open } else { &player.hand };
            self.selected
                .iter()
                .map(|&i| {
                    let lift = if fresh == Some(i) { 0. } else { layout::lift() };
                    (faces[i], points[i] - vec2(0., lift))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let old_stock = self.game.stock.len();
        let before = self.game.pile.len();
        let old_discarded = self.game.discarded_count();
        let old_top = self.game.pile.last().copied();
        let counting = self.before_counting_motion();
        let played = if hidden {
            self.game.play(&[index])
        } else if gambling {
            self.game.gamble()
        } else {
            self.game.play(&self.selected)
        };
        if played {
            let value = self.game.last_card;
            let taken =
                (hidden || gambling) && self.game.pile.is_empty() && self.game.turn != 0 && self.game.players[0].hand.len() > before;
            self.animate(from, layout::pile(), value, hidden || gambling, now, counting);
            if !gambling {
                self.queue_refills(0, old_stock);
            }
            self.queue_pile_clear(old_discarded, value);
            if let Some(f) = &mut self.flight {
                f.prior_pile = Some((before, old_top));
                f.leading = motion::group(self.game.last_public_play(), |face| starts.iter().find(|(c, _)| *c == face).map(|&(_, at)| at));
            }
            self.message = match value {
                Some(c) if taken => format!("You revealed {} and picked up the pile.", compact_card(c)),
                Some(c) if self.game.pile.is_empty() => format!("You played {} and cleared the pile.", compact_card(c)),
                Some(c) if hidden || gambling => format!("You revealed {}.", compact_card(c)),
                Some(c) => format!("You played {}.", compact_card(c)),
                None => "Move played.".into(),
            };
            self.selected.clear();
            self.focus = 0;
            self.bot_ready = now + 0.64;
        }
    }

    fn pickup(&mut self, now: f64) {
        let counting = self.before_counting_motion();
        if self.game.pickup() {
            self.animate(layout::pile(), layout::hand_row(0, 1)[0], None, false, now, counting);
            self.selected.clear();
            self.focus = 0;
            self.message = "You picked up the pile.".into();
            self.bot_ready = now + 0.64;
        }
    }

    fn animate_bot_pickup(&mut self, count: usize, top: Card, revealed: bool) {
        let points = self.hand_row(1);
        // A public, geometric destination, not a reconstruction of private slots.
        let landing = points.get(points.len() / 2).copied().unwrap_or_else(|| layout::hand_row(1, 1)[0]);
        if let Some(f) = &mut self.flight {
            f.pickup = Some(motion::Pickup::new(count, top, landing, revealed));
        }
    }

    fn update_bot(&mut self, now: f64) {
        if self.help || self.game.setup || self.game.is_finished() || self.game.turn != 1 || self.in_motion(now) || now < self.bot_ready {
            return;
        }
        // A browser table miss starts an asynchronous Blob read. Leave the game
        // untouched until the next frame, or use the normal policy on failure.
        #[cfg(target_arch = "wasm32")]
        if self.opponent != Difficulty::Easy
            && self.game.stock.is_empty()
            && self.game.pile.is_empty()
            && (46..=50).contains(&self.game.discarded_count())
        {
            #[link(wasm_import_module = "env")]
            extern "C" {
                fn table_pending() -> bool;
            }
            self.endgame_score.borrow_mut().points(&self.game.observation());
            // SAFETY: the loader returns a boolean and bounds each read to 500 ms.
            if unsafe { table_pending() } {
                return;
            }
        }
        if let Some(mut bot) = self.hard.take() {
            self.apply_bot_turn(now, |game| game.bot_turn_with(&mut bot));
            self.hard = Some(bot);
        } else if let Some(mut bot) = self.standard.take() {
            self.apply_bot_turn(now, |game| game.bot_turn_with(&mut bot));
            self.standard = Some(bot);
        } else {
            self.apply_bot_turn(now, Game::try_bot_turn);
        }
    }

    fn apply_bot_turn(&mut self, now: f64, apply: impl FnOnce(&mut Game) -> Result<Action, BotTurnError>) {
        let zone = self.game.zone();
        let points = self.zone_row(1, zone);
        let open = (zone == Zone::Open).then(|| self.game.players[1].open.clone());
        let from = points.first().copied().unwrap_or_else(|| layout::hand_row(1, 1)[0] + vec2(0., 8.));
        let old_stock = self.game.stock.len();
        let old_pile = self.game.pile.len();
        let old_discarded = self.game.discarded_count();
        let old_top = self.game.pile.last().copied();
        let mut counting = self.before_counting_motion();
        if open.is_some() && !self.reduced_motion && !self.standard_piles[1].is_empty() {
            counting.under_open = self.board_row(1, true);
        }
        let Ok(action) = apply(&mut self.game) else {
            self.bot_ready = now + 0.54;
            return;
        };
        let pickup = self.game.last_public_pickup(1);
        match action {
            Action::Pass => {
                self.message = "The computer had no legal finish and passed.".into();
                return;
            }
            Action::PickUp => {
                self.animate(layout::pile(), from, None, false, now, counting);
                if let Some((count, top)) = pickup {
                    self.animate_bot_pickup(count, top, false);
                }
                // House allows taking the pile at will. Say so without
                // revealing whether the computer had a playable card.
                self.message = match pickup {
                    Some((count, _)) if self.game.rules() == RuleSet::House => {
                        format!("The computer chose to pick up the pile ({count} cards). House rules allow it any time.")
                    }
                    Some((count, _)) => format!("The computer picked up the pile ({count} cards)."),
                    None => "The computer picked up the pile.".into(),
                };
            }
            Action::Gamble | Action::RevealBlind { .. } | Action::Play { .. } => {
                let value = self.game.last_card;
                let blind = matches!(action, Action::Gamble | Action::RevealBlind { .. });
                let from = if action == Action::Gamble { layout::stock() } else { from };
                // The bot's open cards are public, so use the actual slot
                // without ever mapping its hidden cards to hand positions.
                let public_origin = |face| {
                    let slot = if let Some(cards) = &open {
                        cards.iter().position(|&c| c == face)?
                    } else if self.counting && zone == Zone::Hand && !blind {
                        // All unknowns emerge from the same anonymous back.
                        counting.known_hand.iter().position(|&c| c == face).unwrap_or(counting.known_hand.len())
                    } else {
                        return Some(from);
                    };
                    points.get(slot).copied()
                };
                let origin = value.and_then(public_origin).unwrap_or(from);
                let mut leading = Vec::new();
                if !self.reduced_motion {
                    leading = motion::group(self.game.last_public_play(), public_origin);
                }
                if !blind && !self.reduced_motion && (open.is_some() || self.counting) {
                    let faces = open.as_deref().unwrap_or(&counting.known_hand);
                    let played = self.game.last_public_play();
                    // Consume anonymous backs from the left, never the actual hand indices.
                    let unknown = played.iter().filter(|c| !faces.contains(c)).count();
                    let remaining = points
                        .into_iter()
                        .enumerate()
                        .filter_map(|(i, at)| {
                            let stays = faces.get(i).map_or(i >= faces.len() + unknown, |c| !played.contains(c));
                            stays.then_some(at)
                        })
                        .collect();
                    counting.remaining = Some((zone, remaining));
                }
                self.animate(origin, layout::pile(), value, blind, now, counting);
                if !blind {
                    self.queue_refills(1, old_stock);
                }
                self.queue_pile_clear(old_discarded, value);
                if let Some(f) = &mut self.flight {
                    f.prior_pile = Some((old_pile, old_top));
                    f.leading = leading;
                    if blind {
                        f.reveal_portion = motion::Pickup::REVEAL_PORTION;
                    }
                }
                if let Some((count, top)) = pickup {
                    self.animate_bot_pickup(count, top, true);
                }
                let source = if action == Action::Gamble { "tried the top stock card" } else { "revealed a hidden card" };
                let on = |top: Option<Card>| top.map(|t| format!(" on {}", compact_card(t))).unwrap_or_default();
                let played = self.game.last_public_play();
                self.message = match value {
                    Some(c) if pickup.is_some() => {
                        format!("The computer {source}: {}{}. It failed, so it picked up the pile.", compact_card(c), on(old_top))
                    }
                    Some(c) if blind && self.game.pile.is_empty() => {
                        format!("The computer {source}: {}{} and cleared the pile.", compact_card(c), on(old_top))
                    }
                    Some(c) if blind => format!("The computer {source}: {}{}.", compact_card(c), on(old_top)),
                    Some(c) => {
                        let cards = if played.is_empty() { std::slice::from_ref(&c) } else { played };
                        let cleared = if self.game.pile.is_empty() { " and cleared the pile" } else { "" };
                        format!("The computer played {}{cleared}.", describe_play(cards, old_top))
                    }
                    None => "The computer played a move.".into(),
                };
            }
        }
        self.focus = 0;
        self.selected.clear();
        self.bot_ready = now + if self.reduced_motion { 0.28 } else { 0.54 };
    }
}

#[cfg(test)]
mod setup_swap_tests {
    use super::*;

    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    fn table(reduced_motion: bool) -> Table {
        let mut t = Table::new(0., reduced_motion);
        t.game = Game::new(37);
        t.game.players[0].hand = vec![c(12, 0), c(5, 1), c(8, 2)];
        t.game.players[0].open = vec![c(6, 3), c(4, 1), c(7, 0)];
        t.selected = vec![0];
        t
    }

    #[test]
    fn house_setup_refills_then_returns_visible_faces_to_their_sorted_slots() {
        for reduced in [false, true] {
            let mut t = Table::new(0., reduced);
            t.game = Game::new(261);
            t.game.set_rules(RuleSet::House);
            t.selected = vec![0];
            t.stack(0, 1, 1.);
            assert_eq!(t.visible_stock(), if reduced { 33 } else { 34 });
            if !reduced {
                assert_eq!(t.flight.as_ref().unwrap().face, Some(c(3, 2)));
                assert_eq!(t.visible_hand(0), 2);
                t.start(1.1);
                assert!(t.game.setup);
                t.advance_motion(1.31);
                assert_eq!(t.refills[0].1.face, Some(c(3, 0)));
                t.advance_motion(1.7);
            }
            assert!(t.game.can_swap_open(0) && !t.game.can_swap_open(1));
            t.selected = vec![2];
            t.stack(0, 2, 2.);
            t.advance_motion(2.31);
            t.advance_motion(2.7);
            let origins = t.board_row(0, false);
            assert_eq!(origins[2].x - origins[1].x, 25.);
            assert_eq!(origins[4].x - origins[3].x, 74.);
            assert_eq!(t.board_row(0, true).len(), 3);
            t.start(3.);
            assert_eq!(t.visible_stock(), 32);
            assert_eq!(t.visible_hand(0), if reduced { 5 } else { 3 });
            assert_eq!(t.board_row(0, false).len(), 3);
            assert_eq!(t.in_motion(3.), !reduced);
            assert!(t.refills.is_empty());
            if !reduced {
                assert_eq!(t.setup_returns.len(), 2);
                for (i, flight) in t.setup_returns.iter().enumerate() {
                    assert_eq!(flight.from, origins[2 + i]);
                    assert_eq!(flight.face, Some(t.game.players[0].hand[3 + i]));
                    assert_eq!(flight.to, t.hand_row(0)[3 + i]);
                }
                t.advance_motion(3.43);
            }
            assert_eq!(t.visible_hand(0), 5);
            assert_eq!(t.display_order(0, Zone::Hand), vec![3, 4, 0, 2, 1]);
            assert!(!t.in_motion(3.44));
        }
    }

    #[test]
    fn both_known_faces_move_from_actual_slots_to_post_sort_destinations() {
        let mut t = table(false);
        let before = t.hand_row(0);
        let open = t.board_row(0, false)[1];
        let saved_computer = t.game.players[1].clone();
        let hidden = t.game.players[0].hidden.clone();
        t.swap(1, 1.);
        assert!(t.in_motion(1.));
        assert!(t.flight.is_none() && t.refills.is_empty());
        assert_eq!(t.game.players[0].hand[0], c(4, 1));
        assert_eq!(t.game.players[0].open[1], c(12, 0));
        assert_eq!(t.game.players[1].hand, saved_computer.hand);
        assert_eq!(t.game.players[1].open, saved_computer.open);
        assert_eq!(t.game.players[1].hidden, saved_computer.hidden);
        assert_eq!(t.game.players[0].hidden, hidden);
        let swap = t.setup_swap.as_ref().unwrap();
        assert_eq!((swap.outgoing, swap.incoming), (c(12, 0), c(4, 1)));
        assert_eq!(swap.positions(1.), (before[0] - vec2(0., 8.), open));
        let (out, incoming) = swap.positions(1. + SetupSwap::DURATION);
        assert!(out.distance(open) < 0.001);
        assert!(incoming.distance(t.hand_row(0)[0]) < 0.001);
        assert_ne!(before[0], t.hand_row(0)[0]);
        assert_eq!(swap.hand_at(1, 1.), before[1]);
        assert_eq!(swap.hand_at(1, 1. + SetupSwap::DURATION), t.hand_row(0)[1]);
        assert!(swap.positions(1.2).0.x - swap.positions(1.2).1.x > CW);
        assert!(swap.hides(0, Zone::Hand, 0) && swap.hides(0, Zone::Open, 1));
        assert!(!swap.hides(1, Zone::Hand, 0) && !swap.hides(0, Zone::Hidden, 1));
        t.selected.push(0);
        t.swap(0, 1.2);
        assert_eq!(t.game.players[0].open[0], c(6, 3));
        t.advance_motion(1.46);
        assert!(!t.in_motion(1.46) && t.setup_swap.is_none());
        t.swap(0, 1.47);
        assert_eq!(t.game.players[0].open[0], c(4, 1));
    }

    #[test]
    fn reduced_motion_or_disallowed_setup_swap_never_schedules_a_flight() {
        let mut reduced = table(true);
        assert!(reduced.game.setup);
        reduced.swap(1, 1.);
        assert_eq!(reduced.game.players[0].open[1], c(12, 0));
        assert!(reduced.setup_swap.is_none() && !reduced.in_motion(1.));

        let mut closed = table(false);
        closed.game.setup = false;
        closed.swap(1, 1.);
        assert_eq!(closed.game.players[0].open[1], c(4, 1));
        assert!(closed.setup_swap.is_none() && !closed.in_motion(1.));
    }
}

#[cfg(test)]
mod counting_motion_tests {
    use super::*;
    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    fn table(counting: bool) -> Table {
        let mut t = Table::new(0., false);
        t.counting = counting;
        t.game = Game::new(37);
        t.game.setup = false;
        t.game.turn = 1;
        t.game.players[1].hand = vec![c(3, 0)];
        t.game.pile = vec![c(7, 1), c(12, 2)];
        assert!(t.game.pickup());
        t.game.turn = 1;
        t
    }

    fn presented(t: &Table, now: f64) -> Vec<Card> {
        let live = t.game.card_knowledge(0);
        t.presented_opponent_hand(now, live.as_ref()).to_vec()
    }

    #[test]
    fn visible_bot_plays_slide_remaining_cards_without_duplicates() {
        for open in [true, false] {
            for reduced in [false, true] {
                let mut t = table(true);
                t.reduced_motion = reduced;
                let (played, remaining) = (c(7, 1), c(12, 2));
                t.game.stock.clear();
                if open {
                    t.game.players[1].hand.clear();
                    t.game.players[1].open = vec![played, remaining];
                }
                let zone = if open { Zone::Open } else { Zone::Hand };
                let old = t.zone_row(1, zone);
                let slot = t.game.players[1].hand.iter().position(|&c| c == played).unwrap_or(0);
                t.apply_bot_turn(1., |game| {
                    let action = Action::Play {
                        from: if open { palace::bot::VisibleZone::Open } else { palace::bot::VisibleZone::Hand },
                        slots: vec![slot],
                    };
                    assert!(game.apply_action(&action));
                    Ok(action)
                });
                let end = t.zone_row(1, zone)[0];
                assert_ne!(old[1], end);
                for (time, fraction) in [(1., 0.), (1.145, 0.5), (1.29, 1.)] {
                    let frame = t.frame(Vec2::ZERO, time);
                    let visible = frame.cards.iter().filter(|c| c.at.y < 300. && c.face == Some(remaining)).collect::<Vec<_>>();
                    assert_eq!(visible.len(), 1);
                    assert!(visible[0].at.distance(old[1].lerp(end, if reduced { 1. } else { fraction })) < 0.001);
                    assert!(!frame.cards.iter().any(|c| c.at.y < 300. && c.face == Some(played)));
                    if reduced {
                        assert!(frame.flights.is_empty());
                    } else {
                        assert_eq!(frame.flights.len(), 1);
                        let card = &frame.flights[0];
                        assert_eq!(card.face, Some(played));
                        let expected = old[0].lerp(PILE, fraction) + vec2(0., if fraction == 0.5 { 18. } else { 0. });
                        assert!(card.at.distance(expected) < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn counting_flight_is_independent_of_hidden_hand_order() {
        let prepare = |reverse: bool| {
            let mut t = table(true);
            t.game.players[1].hand.push(c(5, 2));
            if reverse {
                t.game.players[1].hand.reverse();
            }
            t.game.pile = vec![c(8, 3)];
            t.game.stock.clear();
            t.update_bot(1.);
            t
        };
        let (a, b) = (prepare(false), prepare(true));
        for time in [1., 1.0725, 1.145, 1.2175, 1.29] {
            let frame = a.frame(Vec2::ZERO, time);
            assert_eq!(frame, b.frame(Vec2::ZERO, time));
            assert_eq!(frame.flights[0].face, Some(c(12, 2)));
            assert_eq!(frame.cards.iter().filter(|card| card.at.y == 107. && card.face.is_none()).count(), 2);
        }
    }

    #[test]
    fn known_remaining_face_survives_play_and_refill_but_played_face_leaves() {
        let mut t = table(true);
        t.game.pile = vec![c(8, 3)];
        t.game.stock = vec![c(9, 0)];
        let queen_summary_slot = t.hand_row(1)[1];
        assert_eq!(presented(&t, 0.9), [c(7, 1), c(12, 2)]);
        t.update_bot(1.);
        let played = t.flight.as_ref().unwrap();
        assert_eq!((played.from, played.face), (queen_summary_slot, Some(c(12, 2))));
        assert_eq!(presented(&t, 1.1), [c(7, 1)]);
        t.advance_motion(1.3);
        assert!(t.flight.is_none() && !t.refills.is_empty());
        assert_eq!(t.visible_opponent_row(), t.hand_row(1)); // Landing targets remain stable.
        assert_eq!(presented(&t, 1.4), [c(7, 1)]);
        t.advance_motion(1.7);
        assert_eq!(presented(&t, 1.7), [c(7, 1)]);
    }

    #[test]
    fn unsuccessful_blind_play_does_not_disclose_new_hand_until_landing() {
        let mut t = table(false);
        t.game.pile = vec![c(14, 3)];
        t.game.stock = vec![c(6, 2)];
        let before = t.visible_opponent_row();
        t.update_bot(1.);
        let flight = t.flight.as_ref().unwrap();
        assert!(flight.is_revealing(1.08));
        assert_eq!(flight.from, STOCK);
        assert_eq!(flight.duration, 0.29);
        assert!(flight.pickup_at(1.16).is_none());
        assert_eq!(t.displayed_pile_at(1.16), (1, Some(c(14, 3))));
        let (_, pickup) = flight.pickup_at(1.22).unwrap();
        assert_eq!((pickup.count, pickup.top), (2, c(6, 2)));
        assert_eq!(t.displayed_pile_at(1.22), (0, None));
        assert!(presented(&t, 1.08).is_empty()); // Still opted out.
        t.counting = true; // While the card is airborne.
        assert_eq!(presented(&t, 1.08), [c(7, 1), c(12, 2)]);
        assert_eq!(t.visible_hand(1), 3);
        assert_eq!(t.visible_opponent_row(), before);
        assert_eq!(presented(&t, 1.22), [c(7, 1), c(12, 2)]);
        assert_eq!(t.visible_hand(1), 3);
        t.advance_motion(1.32);
        assert_eq!(presented(&t, 1.32), [c(6, 2), c(7, 1), c(12, 2), c(14, 3)]);
        assert_eq!(t.visible_hand(1), 5);
        assert_ne!(t.visible_opponent_row(), before);
    }

    #[test]
    fn ten_sweep_retains_only_previously_public_hand_knowledge() {
        let mut t = Table::new(0., false);
        t.counting = true;
        t.game = Game::new(37);
        t.game.setup = false;
        t.game.turn = 1;
        t.game.players[1].hand = vec![c(3, 0)];
        t.game.pile = vec![c(7, 1)];
        assert!(t.game.pickup());
        t.game.turn = 1;
        t.game.players[1].hand.push(c(10, 2));
        t.game.pile = vec![c(12, 3)];
        t.game.stock = vec![c(14, 1)];
        assert_eq!(presented(&t, 0.9), [c(7, 1)]);
        t.update_bot(1.);
        assert_eq!(t.displayed_pile(), (1, Some(c(12, 3))));
        t.advance_motion(1.31);
        assert!(t.pile_clear.is_some());
        assert_eq!(presented(&t, 1.65), [c(7, 1)]);
        assert_eq!(t.displayed_pile(), (2, Some(c(10, 2))));
        assert_eq!(t.visible_hand(1), 2);
        t.advance_motion(2.02);
        assert!(t.pile_clear.is_none() && !t.refills.is_empty());
        assert_eq!(presented(&t, 2.12), [c(7, 1)]);
        assert!(t.refills[0].1.face.is_none());
        t.advance_motion(2.36);
        assert_eq!(presented(&t, 2.36), [c(7, 1)]);
        assert_eq!(t.visible_hand(1), 3);
    }

    #[test]
    fn reduced_motion_surfaces_only_the_settled_pickup() {
        let mut t = table(true);
        t.reduced_motion = true;
        t.game.pile = vec![c(8, 1), c(14, 1)];
        t.game.stock.clear();
        t.update_bot(1.);
        assert!(t.flight.is_none() && !t.in_motion(1.));
        assert_eq!(t.visible_hand(1), 5);
        assert_eq!(presented(&t, 1.), [c(7, 1), c(8, 1), c(12, 2), c(14, 1)]);
    }

    #[test]
    fn plain_pickup_keeps_the_old_faces_and_delays_new_faces() {
        let mut t = table(true);
        t.game.pile = vec![c(14, 1)];
        t.game.stock.clear();
        let before = t.visible_opponent_row();
        t.update_bot(1.);
        let flight = t.flight.as_ref().unwrap();
        assert_eq!(flight.from, PILE);
        assert_eq!(flight.duration, 0.29);
        let (origin, pickup) = flight.pickup_at(1.).unwrap();
        assert_eq!(origin, PILE);
        assert_eq!((pickup.count, pickup.top), (1, c(14, 1)));
        assert_eq!(t.displayed_pile_at(1.14), (0, None));
        let (at, _) = flight.pickup_at(1.2).unwrap();
        assert!(at.y < PILE.y && at.y > 107.);
        let (at, _) = flight.pickup_at(1.29).unwrap();
        assert!(at.distance(t.hand_row(1)[2]) < 0.001);
        assert_eq!(t.visible_opponent_row(), before);
        assert_eq!(presented(&t, 1.2), [c(7, 1), c(12, 2)]);
        assert_eq!(t.visible_hand(1), 3);
        t.advance_motion(1.32);
        assert_eq!(presented(&t, 1.32), [c(7, 1), c(12, 2), c(14, 1)]);
        assert_eq!(t.visible_hand(1), 4);
        assert_ne!(t.visible_opponent_row(), before);
    }
}

#[cfg(test)]
mod refill_tests {
    use super::*;

    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    fn table(seat: usize, reduced_motion: bool) -> Table {
        let mut t = Table::new(0., reduced_motion);
        t.game = Game::new(37);
        t.game.setup = false;
        t.game.turn = seat;
        t.game.players[seat].hand = vec![c(5, 0), c(5, 1), c(9, 0)];
        t.game.stock = vec![c(7, 0), c(11, 3)];
        t
    }

    #[test]
    fn ten_lands_then_the_full_pile_leaves_then_each_draw_plays() {
        let mut t = table(0, false);
        t.game.pile = vec![c(3, 0), c(5, 2), c(8, 3)];
        t.game.players[0].hand[0] = c(10, 0);
        t.selected = vec![0];
        t.play(None, 1.);
        assert!(t.game.pile.is_empty());
        assert_eq!(t.game.turn, 0);
        assert_eq!(t.displayed_pile(), (3, Some(c(8, 3))));
        assert_eq!(t.visible_stock(), 2);

        t.advance_motion(1.31);
        assert!(t.flight.is_none() && t.in_motion(1.32));
        assert_eq!(t.displayed_pile(), (4, Some(c(10, 0))));
        assert_eq!(t.visible_stock(), 2);
        t.advance_motion(1.75);
        assert!(t.pile_clear.is_some());
        assert_eq!(t.visible_hand(0), 2);

        t.advance_motion(2.02);
        assert!(t.pile_clear.is_none() && t.in_motion(2.03));
        assert_eq!(t.displayed_pile(), (0, None));
        assert_eq!(t.visible_stock(), 1);
        assert_eq!(t.refills[0].1.began, 2.02);
        t.advance_motion(2.36);
        assert!(!t.in_motion(2.36));
        assert_eq!(t.visible_hand(0), 3);
    }

    #[test]
    fn four_of_a_kind_and_bot_tens_stage_clears_and_only_public_faces() {
        let mut t = table(0, false);
        t.game.pile = vec![c(3, 0), c(5, 2), c(5, 3)];
        t.selected = vec![0, 1];
        t.play(None, 1.);
        let burn = t.pile_clear.as_ref().unwrap();
        assert_eq!((burn.count, burn.top), (5, c(5, 0)));
        assert_eq!(t.flight.as_ref().unwrap().leading[0].1, c(5, 1));
        assert_eq!(t.game.discarded_count(), 5);
        assert_eq!(t.refills.len(), 2);

        let mut t = table(1, false);
        t.counting = true;
        t.game.pile = vec![c(12, 0)];
        t.game.players[1].hand = vec![c(10, 1)];
        t.update_bot(1.);
        let burn = t.pile_clear.as_ref().unwrap();
        assert_eq!((burn.count, burn.top), (2, c(10, 1)));
        assert_eq!(t.refills.len(), 2);
        assert!(t.refills.iter().all(|(_, f)| f.face.is_none() && !f.flip));
        t.advance_motion(1.31);
        t.update_bot(1.8);
        assert_eq!(t.game.discarded_count(), 2);
        assert!(t.pile_clear.is_some());
    }

    #[test]
    fn reduced_motion_never_stages_a_clear_and_failures_are_not_clears() {
        let mut t = table(0, true);
        t.game.players[0].hand[0] = c(10, 0);
        t.selected = vec![0];
        t.play(None, 1.);
        assert_eq!(t.game.discarded_count(), 1);
        assert!(!t.in_motion(1.));
        assert!(t.pile_clear.is_none() && t.refills.is_empty());
        assert_eq!(t.displayed_pile(), (0, None));

        let mut t = table(0, false);
        t.game.pile.push(c(12, 0));
        t.play(None, 1.); // A blind jack loses to the queen and picks up.
        assert_eq!(t.game.discarded_count(), 0);
        assert!(t.pile_clear.is_none());
        assert!(t.game.pile.is_empty());
        assert_eq!(t.displayed_pile(), (1, Some(c(12, 0))));
        assert_eq!([0, 1, 2, 8, 52].map(crate::render::pile_layers), [0, 0, 1, 7, 7]);
    }

    #[test]
    fn pair_refills_in_order_and_locks_until_the_last_card_lands() {
        let mut t = table(0, false);
        t.selected = vec![0, 1];
        t.play(None, 1.);
        assert_eq!((t.visible_stock(), t.visible_hand(0)), (2, 1));
        assert_eq!(t.refills.len(), 2);
        t.advance_motion(1.3);
        assert!(t.flight.is_none());
        assert_eq!((t.visible_stock(), t.visible_hand(0)), (1, 1));
        let (_, f) = &t.refills[0];
        let slots = row(3, 500., 552., 718., HAND_STEP);
        assert_eq!(t.display_order(0, Zone::Hand), [2, 0, 1]); // 7, 9, J
        assert_eq!((f.from, f.to, f.face), (STOCK, slots[2], Some(c(11, 3))));
        assert_eq!(t.refills[1].1.to, slots[0]);
        assert!(f.is_revealing(1.4));
        t.advance_motion(1.65);
        assert_eq!((t.visible_stock(), t.visible_hand(0)), (0, 2));
        assert_eq!(t.refills[0].1.face, Some(c(7, 0)));
        assert!(t.in_motion(1.8));
        t.update_bot(1.8);
        assert_eq!(t.game.pile.len(), 2);
        t.advance_motion(2.);
        assert!(!t.in_motion(2.));
        assert_eq!((t.visible_stock(), t.visible_hand(0)), (0, 3));
        t.update_bot(2.);
        assert_eq!(t.game.pile.len(), 2);
    }

    #[test]
    fn computer_refills_use_only_backs_even_with_counting() {
        let mut t = table(1, false);
        t.counting = true;
        t.update_bot(1.);
        assert_eq!(t.refills.len(), 2);
        for (seat, f) in &t.refills {
            assert_eq!(*seat, 1);
            assert!(f.face.is_none() && !f.flip);
            assert_eq!(f.from, STOCK);
            assert!(t.hand_row(1).contains(&f.to));
        }
    }

    #[test]
    fn actual_refills_only_even_with_a_short_stock_or_large_hand() {
        for remaining in 0..=1 {
            let mut t = table(0, false);
            t.game.stock.truncate(remaining);
            t.selected = vec![0, 1];
            t.play(None, 1.);
            assert_eq!(t.refills.len(), remaining);
        }
        let mut t = table(0, false);
        t.game.players[0].hand.push(c(3, 0));
        t.selected = vec![0];
        t.play(None, 1.);
        assert!(t.refills.is_empty());
    }

    #[test]
    fn blind_stock_play_is_not_a_refill_for_either_seat() {
        for seat in 0..2 {
            let mut t = table(seat, false);
            t.game.pile.push(c(12, 1));
            if seat == 0 {
                t.play(None, 1.);
            } else {
                t.update_bot(1.);
            }
            assert_eq!(t.game.stock.len(), 1);
            assert!(t.refills.is_empty());
            assert_eq!(t.flight.as_ref().unwrap().from, STOCK);
        }
    }

    #[test]
    fn setup_stacking_draws_and_reduced_motion_settles_immediately() {
        for reduced in [true, false] {
            let mut t = table(0, reduced);
            t.game.setup = true;
            t.game.players[1].open[0] = c(5, 2);
            t.selected = vec![0];
            t.stack(1, 0, 1.);
            assert_eq!(t.in_motion(1.), !reduced);
            assert_eq!(t.visible_hand(0), if reduced { 3 } else { 2 });
            assert_eq!(t.refills.len(), if reduced { 0 } else { 1 });
        }
    }
}

fn at_point(positions: &[Vec2], m: Vec2) -> Option<usize> {
    positions.iter().rposition(|&p| box_rect(p).contains(m))
}

#[cfg(test)]
mod quick_play_tests {
    use super::*;

    fn table() -> Table {
        let mut t = Table::new(0., true);
        t.game = Game::new(17);
        t.game.setup = false;
        t.game.stock.clear();
        t.game.players[0].hand = vec![
            Card::new(Rank::Six, Suit::Spades),
            Card::new(Rank::Eight, Suit::Spades),
            Card::new(Rank::Six, Suit::Hearts),
            Card::new(Rank::Six, Suit::Clubs),
        ];
        t
    }

    fn click(t: &mut Table, i: usize, mark: bool) {
        let m = t.zone_row(0, t.game.zone())[i] + vec2(20., 25.);
        t.click_in_play(m, mark, 1.);
    }

    #[test]
    fn sorted_hand_routes_visual_clicks_and_marks_to_stable_engine_slots() {
        let mut t = table();
        let original = t.game.players[0].hand.clone();
        let slots = row(4, 500., 552., 718., HAND_STEP);
        assert_eq!(t.display_order(0, Zone::Hand), [0, 2, 3, 1]);
        assert_eq!(t.display_order(1, Zone::Hand), [0, 1, 2]);
        assert_eq!(t.game.players[0].hand, original);
        let at = |i: usize| slots[i] + vec2(20., 25.);
        t.click_in_play(at(3), false, 1.);
        assert_eq!(t.game.pile, [original[1]]);

        let mut t = table();
        t.click_in_play(at(1), true, 1.);
        t.click_in_play(at(2), false, 1.);
        assert_eq!(t.game.pile, [original[3], original[2]]);
        assert_eq!(t.game.players[0].hand, [original[0], original[1]]);
    }

    #[test]
    fn setup_and_overlapping_hand_use_the_card_on_top() {
        let mut t = table();
        t.game.setup = true;
        let eight = t.game.players[0].hand[1];
        let p = row(4, 500., 552., 718., HAND_STEP)[3] + vec2(10., 10.);
        let i = t.own_card_at(Zone::Hand, p).unwrap();
        t.choose(i);
        t.swap(0, 1.);
        assert_eq!(t.game.players[0].open[0], eight);
        let p = &mut t.game.players[0];
        p.hand = Rank::ALL.into_iter().rev().map(|rank| Card::new(rank, Suit::Spades)).collect();
        let second = row(13, 500., 552., 718., HAND_STEP)[1] + vec2(1., 10.);
        assert_eq!(t.own_card_at(Zone::Hand, second), Some(11));
        assert_eq!(t.hovered_card(second, 2.), Some((0, Zone::Hand, 11)));
        t.selected = vec![11];
        assert_eq!(t.hovered_card(second - vec2(0., 16.), 2.), Some((0, Zone::Hand, 11)));
        t.help = true;
        assert_eq!(t.hovered_card(second, 2.), None);
        t.help = false;
        t.reduced_motion = false;
        assert_eq!(t.hovered_card(second, 0.2), None);
    }

    #[test]
    fn pair_flight_follows_the_face_not_the_first_mark() {
        for (first, last, lift) in [(2, 0, 0.), (0, 2, 8.)] {
            let mut t = table();
            t.reduced_motion = false;
            let source = t.hand_row(0)[0] - vec2(0., lift);
            let face = t.game.players[0].hand[0];
            click(&mut t, first, true);
            click(&mut t, last, false);
            let flight = t.flight.as_ref().unwrap();
            assert_eq!((flight.from, flight.face), (source, Some(face)));
            assert_eq!(t.game.pile.last(), Some(&face));
        }
    }

    #[test]
    fn bot_plays_from_the_matching_face_up_slot() {
        let mut t = table();
        t.reduced_motion = false;
        t.game.turn = 1;
        t.game.players[1].hand.clear();
        let ace = Card::new(Rank::Ace, Suit::Hearts);
        t.game.players[1].open = vec![Card::new(Rank::Four, Suit::Spades), ace];
        t.game.pile = vec![Card::new(Rank::King, Suit::Clubs)];
        let source = t.board_row(1, false)[1];
        t.update_bot(1.);
        let flight = t.flight.as_ref().unwrap();
        assert_eq!((flight.from, flight.face), (source, Some(ace)));
    }

    #[test]
    fn bot_group_uses_anonymous_origins_and_does_not_extend_the_turn() {
        let mut t = table();
        t.reduced_motion = false;
        t.game.turn = 1;
        let hand = vec![Card::new(Rank::Eight, Suit::Hearts), Card::new(Rank::Four, Suit::Spades), Card::new(Rank::Four, Suit::Clubs)];
        t.game.players[1].hand = hand.clone();
        let anonymous = t.hand_row(1)[0];
        t.update_bot(1.);
        let f = t.flight.as_ref().unwrap();
        assert_eq!(f.leading, [(anonymous, hand[2])]);
        assert_eq!((f.from, f.face), (anonymous, Some(hand[1])));
        t.advance_motion(1.30);
        assert!(!t.in_motion(1.30));
    }

    #[test]
    fn singles_are_immediate_even_with_a_pair_available() {
        let mut t = table();
        click(&mut t, 2, false);
        assert_eq!(t.game.pile, [Card::new(Rank::Six, Suit::Hearts)]);
        assert_eq!(t.game.turn, 1);
        assert!(t.selected.is_empty());
        click(&mut t, 0, false);
        assert_eq!(t.game.pile.len(), 1);
    }

    #[test]
    fn mark_then_click_matching_final_card_or_confirm_marked_group() {
        for (confirm, expected) in [(0, 2), (3, 3)] {
            let mut t = table();
            click(&mut t, 0, true);
            click(&mut t, 2, true);
            assert!(t.game.pile.is_empty());
            click(&mut t, confirm, false);
            assert_eq!(t.game.pile.len(), expected);
            assert!(t.game.pile.iter().all(|c| c.rank == Rank::Six));
            assert!(t.selected.is_empty());
        }
    }

    #[test]
    fn open_pairs_and_blind_reveal_use_their_own_rows() {
        let mut t = table();
        t.game.players[0].hand.clear();
        t.game.players[0].open = vec![Card::new(Rank::Five, Suit::Spades), Card::new(Rank::Five, Suit::Hearts)];
        click(&mut t, 1, true);
        click(&mut t, 0, false);
        assert_eq!(t.game.pile.len(), 2);
        t.game.turn = 0;
        assert_eq!(t.game.zone(), Zone::Hidden);
        let card = t.game.players[0].hidden[1];
        click(&mut t, 1, true);
        assert_eq!(t.game.players[0].hidden.len(), 3);
        click(&mut t, 1, false);
        assert_eq!(t.game.last_card, Some(card));
    }

    fn house_table() -> Table {
        let mut t = table();
        t.game.setup = true;
        assert!(t.game.set_rules(RuleSet::House));
        t.game.setup = false;
        t.game.pile.push(Card::new(Rank::Five, Suit::Spades));
        t.game.stock.push(Card::new(Rank::Nine, Suit::Diamonds));
        assert!(t.can_gamble() && t.has_play() && t.game.can_pickup());
        t
    }

    #[test]
    fn human_can_click_stock_instead_of_the_lowest_opening_hand_card() {
        let mut t = Table::new(0., false);
        t.game = Game::new(261);
        assert!(t.game.set_rules(RuleSet::House));
        let hand = t.game.players[0].hand.clone();
        let top_slot = t.game.stock.len() - 1;
        let other_rank = t.game.stock.iter().position(|c| ![Rank::Three, Rank::Ten].contains(&c.rank)).unwrap();
        t.game.stock.swap(top_slot, other_rank);
        let stock_top = t.game.stock[top_slot];
        t.start(1.);
        assert_eq!(t.game.turn, 0);
        assert!(t.game.can_play(0) && t.can_gamble());
        t.choose(0);
        t.click_in_play(STOCK + vec2(12., 12.), false, 1.1);
        assert_eq!(t.game.pile, [stock_top]);
        assert_eq!(t.game.players[0].hand, hand);
        assert_eq!(t.game.stock.len(), top_slot);
        assert!(t.selected.is_empty());
        let flight = t.flight.as_ref().unwrap();
        assert_eq!((flight.from, flight.to, flight.face), (STOCK, PILE, Some(stock_top)));
        assert!(flight.flip && flight.is_revealing(1.11));
    }

    #[test]
    fn voluntary_draw_never_hijacks_a_direct_or_marked_play() {
        for pair in [false, true] {
            let mut t = house_table();
            if pair {
                click(&mut t, 0, true);
                click(&mut t, 2, true);
                t.play(None, 1.);
            } else {
                click(&mut t, 0, false);
            }
            assert_eq!(t.game.last_card.unwrap().rank, Rank::Six);
            assert_eq!(t.game.pile.len(), if pair { 3 } else { 2 });
        }
        let mut t = house_table();
        click(&mut t, 0, true);
        t.click_in_play(STOCK + vec2(12., 12.), false, 1.);
        assert_eq!(t.game.last_card.unwrap().rank, Rank::Nine);
        assert!(t.selected.is_empty() && t.game.stock.is_empty());
        assert_eq!(t.game.players[0].hand.len(), 4);
        let mut t = house_table();
        t.pickup(1.);
        assert_eq!(t.game.players[0].hand.len(), 5);
        assert_eq!(t.game.turn, 1);
        t.redeal(2.);
        assert!(t.game.setup && t.game.rules() == RuleSet::House);
        assert!(t.game.set_rules(RuleSet::Standard));
    }

    #[test]
    fn invalid_finish_group_does_not_trap_the_ui_and_pass_works_for_both_seats() {
        let mut t = house_table();
        t.game.pile.clear();
        t.game.stock.clear();
        t.game.players[0].hidden.clear();
        t.game.players[0].open.clear();
        t.game.players[0].hand = vec![Card::new(Rank::Ten, Suit::Spades), Card::new(Rank::Ten, Suit::Hearts)];
        click(&mut t, 0, true);
        click(&mut t, 1, false);
        assert!(t.selected.is_empty() && t.message.contains("cannot finish"));
        assert_eq!(t.game.players[0].hand.len(), 2);
        click(&mut t, 0, false);
        assert!(t.game.can_pass());
        t.play(None, 2.);
        assert_eq!(t.game.turn, 1);
        t.game.players.swap(0, 1);
        t.update_bot(3.);
        assert_eq!(t.game.turn, 0);
        assert!(t.message.contains("passed"));
    }

    #[test]
    fn house_run_can_be_marked_out_of_order_against_an_ace_and_flies_from_its_high_card() {
        let mut t = house_table();
        t.game.pile = vec![Card::new(Rank::Ace, Suit::Diamonds)];
        t.game.players[0].hand =
            vec![Card::new(Rank::Three, Suit::Spades), Card::new(Rank::Four, Suit::Clubs), Card::new(Rank::Two, Suit::Diamonds)];
        t.reduced_motion = false;
        let high = t.hand_row(0)[1] - vec2(0., 8.);
        click(&mut t, 1, true);
        click(&mut t, 0, true);
        assert!(t.game.selected_top(&t.selected).is_none());
        t.play(None, 1.);
        assert_eq!(t.selected, [1, 0]);
        assert_eq!(t.game.stock.len(), 1);
        click(&mut t, 2, false);
        assert_eq!(t.game.pile.iter().map(|c| c.rank).collect::<Vec<_>>(), [Rank::Ace, Rank::Two, Rank::Three, Rank::Four]);
        let flight = t.flight.as_ref().unwrap();
        assert_eq!(flight.from, high);
        assert_eq!(flight.face, Some(Card::new(Rank::Four, Suit::Clubs)));
        let starts = row(3, 500., 552., 718., HAND_STEP);
        assert_eq!(
            flight.leading,
            [(starts[0], Card::new(Rank::Two, Suit::Diamonds)), (starts[1] - vec2(0., 8.), Card::new(Rank::Three, Suit::Spades)),]
        );
        assert_eq!(flight.duration, 0.29);
        assert_eq!(t.refills.len(), 1);
    }

    #[test]
    fn stock_click_requires_a_legal_draw_and_unlocked_input() {
        let mut t = table();
        t.game.stock.push(Card::new(Rank::Nine, Suit::Diamonds));
        let stock = STOCK + vec2(12., 12.);
        t.click_in_play(stock, false, 1.);
        assert_eq!(t.game.stock.len(), 1);
        t.game.pile.push(Card::new(Rank::Nine, Suit::Spades));
        assert!(t.can_gamble());
        click(&mut t, 0, false);
        t.click_in_play(stock, true, 1.);
        t.help = true;
        t.click_in_play(stock, false, 1.);
        t.help = false;
        t.reduced_motion = false;
        t.click_in_play(stock, false, 0.1);
        assert_eq!(t.game.stock.len(), 1);
        t.click_in_play(stock, false, 1.);
        assert!(t.game.stock.is_empty());
        assert_eq!(t.game.last_card, Some(Card::new(Rank::Nine, Suit::Diamonds)));
        assert_eq!(t.game.pile.len(), 2);
    }
}

#[cfg(test)]
mod stock_relead_ui_tests {
    use super::*;

    fn card(rank: u8) -> Card {
        Card::try_from((rank, 0)).unwrap()
    }

    #[test]
    fn stock_click_can_lead_after_the_opponent_picks_up() {
        let mut table = Table::from_seed(0., true, RuleSet::House, DealSize::STANDARD, 1);
        table.game.setup = false;
        table.game.turn = 1;
        table.game.players[0].hand = vec![card(3), card(4), card(5)];
        table.game.players[1].hand = vec![card(6)];
        table.game.pile = vec![card(9)];
        table.game.stock = vec![card(7), card(8)];

        assert!(table.game.apply_action(&Action::PickUp));
        assert_eq!(table.game.turn, 0);
        assert!(table.controls(5.).stock && table.has_play());
        table.step(Input { pointer: STOCK + vec2(7., 9.), click: true, ..Input::default() }, 5.);
        assert_eq!(table.game.pile, [card(8)]);
        assert_eq!(table.game.stock, [card(7)]);
        assert_eq!(table.game.players[0].hand, [card(3), card(4), card(5)]);
        assert_eq!(table.game.turn, 1);
    }

    #[test]
    fn stock_click_on_relead_is_optional_and_respects_the_clear_animation_lock() {
        let mut table = Table::from_seed(0., false, RuleSet::House, DealSize::STANDARD, 1);
        table.game.setup = false;
        table.game.players[0].hand = vec![card(3), card(4), card(5), card(10)];
        table.game.pile = vec![card(9)];
        table.game.stock = vec![card(6), card(7)];
        let play = |table: &mut Table, hand_index, now| {
            let pointer = table.hand_row(0)[hand_index] + vec2(7., 9.);
            table.step(Input { pointer, click: true, down: true, ..Input::default() }, now);
            table.step(Input { pointer, release: true, ..Input::default() }, now + 0.01);
        };
        let draw = |table: &mut Table, now| {
            let pointer = STOCK + vec2(7., 9.);
            table.step(Input { pointer, click: true, ..Input::default() }, now);
        };

        play(&mut table, 3, 5.);
        assert!(table.game.pile.is_empty() && table.game.can_gamble());
        assert!(table.in_motion(5.05) && !table.controls(5.05).stock);
        draw(&mut table, 5.05);
        assert_eq!(table.game.stock, [card(6), card(7)]);
        table.step(Input::default(), 5.31);
        table.step(Input::default(), 7.);
        assert!(table.controls(7.).stock && table.has_play());

        let before = table.game.clone();
        draw(&mut table, 7.);
        assert_eq!(table.game.last_card, Some(card(7)));
        assert_eq!(table.game.stock, [card(6)]);
        assert_eq!(table.game.players[0].hand, before.players[0].hand);
        assert!(table.flight.as_ref().is_some_and(|flight| flight.flip && flight.from == STOCK));

        let mut other = Table::new(0., true);
        other.game = before;
        play(&mut other, 0, 7.);
        assert_eq!(other.game.pile, [card(3)]);
        assert_eq!(other.game.players[0].hand, [card(4), card(5), card(7)]);
    }
}

#[cfg(test)]
mod bot_message_tests {
    use super::*;

    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    #[test]
    fn names_every_card_of_a_group_or_straight_and_what_it_beat() {
        let ace = c(14, 0);
        assert_eq!(describe_play(&[c(7, 1)], Some(c(5, 2))), format!("{} on {}", c(7, 1), c(5, 2)));
        assert_eq!(describe_play(&[c(7, 1), c(7, 2)], None), "two 7s");
        assert_eq!(describe_play(&[c(2, 0), c(3, 1), c(4, 2)], Some(ace)), format!("the straight 2\u{2013}4 on {ace}"));
    }
}
