//! Deterministic two-player Palace (Swedish Vändtia), independent of rendering.
//!
//! The default follows Svenska Bridgeförbundet's two-page rules. Explicit
//! conventions where the source is silent: seat order 0→1 breaks opening
//! ties, a ten retains its nominal rank in the opening comparison, and a
//! pre-play setup stack refills its owner's hand to the deal size.
pub mod bot;
mod card;
pub mod counting;
pub mod hard_bot;
pub mod neural_bot;
mod repetition;
pub mod rl;
use bot::{ClearReason, HeuristicBot, PublicEvent, RevealSource, VisibleZone, HISTORY_LIMIT};
pub use card::{Card, CardCodeError, Rank, Suit};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Zone {
    Hand,
    Open,
    Hidden,
}

/// An adjudicated draw, not a time or simulation limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawReason {
    NoFinishers,
    ThreefoldRepetition,
}

/// Public preset, fixed on the first setup stack or the start of play.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RuleSet {
    #[default]
    Standard,
    House,
}

impl RuleSet {
    /// A pickup or stock gamble only proves a blocked hand under Standard.
    pub(crate) fn requires_blocked_play(self) -> bool {
        self == Self::Standard
    }

    fn can_finish_with(self, rank: Rank) -> bool {
        self == Self::Standard || !matches!(rank, Rank::Two | Rank::Ten | Rank::Ace)
    }
}

/// Number of cards in each starting row, also the hand refill target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DealSize(u8);

impl DealSize {
    pub const ALL: [Self; 8] = [Self(1), Self(2), Self(3), Self(4), Self(5), Self(6), Self(7), Self(8)];
    pub const STANDARD: Self = Self(3);

    pub const fn new(n: u8) -> Option<Self> {
        if n >= 1 && n <= 8 {
            Some(Self(n))
        } else {
            None
        }
    }

    pub const fn get(self) -> usize {
        self.0 as usize
    }
}

impl Default for DealSize {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl RuleSet {
    pub const fn deal_size(self, house_size: DealSize) -> DealSize {
        match self {
            Self::Standard => DealSize::STANDARD,
            Self::House => house_size,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub hand: Vec<Card>,
    pub open: Vec<Card>,
    pub hidden: Vec<Card>,
}

impl Player {
    pub fn row(&self, zone: Zone) -> &[Card] {
        match zone {
            Zone::Hand => &self.hand,
            Zone::Open => &self.open,
            Zone::Hidden => &self.hidden,
        }
    }
}

/// An actual public exchange during the computer's opening arrangement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PublicSetupSwap {
    /// Position in the computer's initially face-up row.
    pub slot: usize,
    /// Previously face-up card that returns to the computer's hand.
    pub outgoing: Card,
    /// Only public after it reaches the face-up row, never while airborne.
    pub incoming: Card,
}

/// Presentation script for an observer-visible deal, in public board order.
/// Incoming cards must not be shown before their respective swaps land.
/// No card here ever identifies a physical position in the computer's hand.
#[derive(Clone, Debug)]
pub struct PublicBotSetup {
    pub initial_open: Vec<Card>,
    pub swaps: Vec<PublicSetupSwap>,
    /// Final display slot for each card once all exchanges have landed.
    pub final_slots: Vec<usize>,
}

impl PublicBotSetup {
    fn new(initial_open: Vec<Card>, final_open: &[Card]) -> Self {
        let arrivals = final_open.iter().copied().filter(|c| !initial_open.contains(c));
        let swaps: Vec<_> = initial_open
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, c)| !final_open.contains(c))
            .zip(arrivals)
            .map(|((slot, outgoing), incoming)| PublicSetupSwap { slot, outgoing, incoming })
            .collect();
        let mut exchanged = initial_open.clone();
        for change in &swaps {
            exchanged[change.slot] = change.incoming;
        }
        let final_slots =
            exchanged.iter().map(|card| final_open.iter().position(|c| c == card).expect("exchanges match the final public set")).collect();
        Self { initial_open, swaps, final_slots }
    }
}

#[derive(Clone, Debug)]
pub struct Game {
    pub players: [Player; 2],
    pub stock: Vec<Card>,
    pub pile: Vec<Card>,
    pub turn: usize,
    pub winner: Option<usize>,
    pub setup: bool,
    pub last_card: Option<Card>,
    rules: RuleSet,
    deal_size: DealSize,
    discarded: Vec<Card>,
    memory: counting::PublicMemory,
    setup_stacked: bool,
    // These identities mark temporary *public* cards in players[0].open.
    // The cards live in that zone only; rank alone cannot distinguish
    // additions from two equal base cards dealt into different slots.
    setup_extras: Vec<Card>,
    empty_slots: u8,
    observer_setup: Option<PublicBotSetup>,
    rng: u64,
    forced_lead: Option<Rank>,
    // A House clear gives the same player a choice between hand and stock.
    // Always false once the stock runs out, so irrelevant to repetition.
    stock_relead: bool,
    history: VecDeque<PublicEvent>,
    repetitions: repetition::Repetitions,
}

fn choose(rng: &mut u64, max: usize) -> usize {
    let n = max as u64;
    let t = n.wrapping_neg() % n;
    loop {
        *rng = rng.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = *rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        if z >= t {
            return (z % n) as usize;
        }
    }
}

// Policy preference, distinct from nominal rank order.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum ReserveValue {
    Ordinary(Rank),
    Reset,
    Clear,
    Withhold,
}

fn reserve_value(rank: Rank) -> ReserveValue {
    match rank {
        Rank::Two => ReserveValue::Reset,
        Rank::Ten => ReserveValue::Clear,
        ordinary => ReserveValue::Ordinary(ordinary),
    }
}

fn plays_on(rank: Rank, top: Option<Rank>) -> bool {
    matches!(rank, Rank::Two | Rank::Ten) || top.is_none_or(|top| top == Rank::Two || rank >= top)
}

/// One manual setup operation. Indices refer to the current deal only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupStep {
    Fill { hand: usize, slot: usize },
    Swap { hand: usize, open: usize },
    Stack { hand: usize, seat: usize, open: usize },
    Return { open: usize },
}

/// Once returns begin, never stack a returned card again in the same run.
#[derive(Default)]
pub struct AutoDraw {
    returning: bool,
}

impl AutoDraw {
    pub fn next_step(&mut self, game: &Game) -> Option<SetupStep> {
        if !game.setup {
            return None;
        }
        if game.rules == RuleSet::Standard {
            return game.standard_draw_step();
        }
        let p = &game.players[0];
        if !self.returning && !game.stock.is_empty() {
            if let Some(slot) = (0..game.deal_size.get()).find(|&i| game.setup_empty(i)) {
                // Prefer cards already returned to hand over exposing a new one.
                if let Some(hand) = p.hand.len().checked_sub(1) {
                    return Some(SetupStep::Fill { hand, slot });
                }
            } else if let Some(step) = hard_bot::setup::next_stack(game) {
                return Some(step);
            }
        }
        self.returning = true;
        // Lift extras first, then bases right to left. A repeated run
        // restores the same bases from the end of the hand.
        let open = (0..p.open.len()).rev().find(|&i| game.is_setup_extra(i)).or_else(|| p.open.len().checked_sub(1))?;
        Some(SetupStep::Return { open })
    }
}

impl Game {
    pub fn new(seed: u64) -> Self {
        Self::with_rules(seed, RuleSet::Standard, DealSize::STANDARD)
    }

    /// The deal parameters are immutable for this deal. Standard always
    /// uses three, even when reusing a larger saved House preference.
    pub fn with_rules(seed: u64, rules: RuleSet, house_size: DealSize) -> Self {
        Self::deal(seed, rules, house_size, false)
    }

    /// The same seeded deal, for a client which shows the initial face-up
    /// row and public exchanges. Its observation legitimately remembers
    /// the once-public cards returned to the opponent's hand.
    /// Headless callers which do not present that sequence use `with_rules`.
    pub fn with_observed_setup(seed: u64, rules: RuleSet, house_size: DealSize) -> Self {
        Self::deal(seed, rules, house_size, true)
    }

    pub fn public_bot_setup(&self) -> Option<&PublicBotSetup> {
        self.observer_setup.as_ref()
    }

    fn deal(seed: u64, rules: RuleSet, house_size: DealSize, observed_setup: bool) -> Self {
        let mut game = Self::raw_deal(seed, rules, house_size);
        let n = game.deal_size.get();
        let bot = &mut game.players[1];
        let initial_open = observed_setup.then(|| bot.open.clone());
        bot.hand.append(&mut bot.open);
        bot.hand.sort_by_key(|card| reserve_value(card.rank));
        bot.open = bot.hand.split_off(n);
        game.observer_setup = initial_open.map(|open| PublicBotSetup::new(open, &bot.open));
        if let Some(setup) = &game.observer_setup {
            for change in &setup.swaps {
                game.memory.picked_up(1, &[change.outgoing]);
            }
        }
        game
    }

    fn raw_deal(seed: u64, rules: RuleSet, house_size: DealSize) -> Self {
        let deal_size = rules.deal_size(house_size);
        let n = deal_size.get();
        let mut rng = seed;
        let mut stock: Vec<Card> = Card::deck().collect();
        for i in (1..stock.len()).rev() {
            let j = choose(&mut rng, i + 1);
            stock.swap(i, j);
        }
        let mut players: [Player; 2] = std::array::from_fn(|_| Player::default());
        for p in &mut players {
            p.hidden.extend((0..n).map(|_| stock.pop().unwrap()));
        }
        for p in &mut players {
            p.open.extend((0..n).map(|_| stock.pop().unwrap()));
        }
        for p in &mut players {
            p.hand.extend((0..n).map(|_| stock.pop().unwrap()));
        }
        Self {
            stock,
            setup: true,
            rng,
            history: VecDeque::with_capacity(HISTORY_LIMIT),
            ..Self::from_position(rules, deal_size, players, 0)
        }
    }

    /// A position after the opening with these rows and nothing else on the
    /// table: no stock, pile, discards or remembered events. Set whatever
    /// else is known with struct update syntax.
    pub(crate) fn from_position(rules: RuleSet, deal_size: DealSize, players: [Player; 2], turn: usize) -> Self {
        Self {
            players,
            stock: Vec::new(),
            pile: Vec::new(),
            turn,
            winner: None,
            setup: false,
            last_card: None,
            rules,
            deal_size,
            discarded: Vec::new(),
            memory: Default::default(),
            setup_stacked: false,
            setup_extras: Vec::new(),
            empty_slots: 0,
            observer_setup: None,
            rng: 0,
            forced_lead: None,
            stock_relead: false,
            history: VecDeque::new(),
            repetitions: Default::default(),
        }
    }

    pub fn rules(&self) -> RuleSet {
        self.rules
    }

    pub fn deal_size(&self) -> DealSize {
        self.deal_size
    }

    /// The public cards of the last visible play, in pile order. A clear
    /// belongs to the same action; don't look past a pickup, pass or reveal.
    pub fn last_public_play(&self) -> &[Card] {
        let mut events = self.history.iter().rev();
        let event = match events.next() {
            Some(PublicEvent::Cleared { .. }) => events.next(),
            event => event,
        };
        match event {
            Some(PublicEvent::Played { cards, .. }) => cards,
            _ => &[],
        }
    }

    /// Every public event still remembered, oldest first.
    pub fn public_history(&self) -> impl DoubleEndedIterator<Item = &bot::PublicEvent> {
        self.history.iter()
    }

    /// The latest pickup is public, including the failed reveal on top.
    /// No information about the recipient's other cards is exposed.
    pub fn last_public_pickup(&self, recipient: usize) -> Option<(usize, Card)> {
        match self.history.back() {
            Some(PublicEvent::PickedUp { seat, cards }) if *seat == recipient => Some((cards.len(), *cards.last()?)),
            _ => None,
        }
    }

    pub fn can_set_rules(&self) -> bool {
        self.setup && self.empty_slots == 0 && !self.setup_stacked && self.winner.is_none()
    }

    /// The two presets stack differently. Do not mix them in one deal.
    pub fn set_rules(&mut self, rules: RuleSet) -> bool {
        if !self.can_set_rules() || rules.deal_size(self.deal_size) != self.deal_size {
            return false; // a different size needs a fresh deal, not a one-sided redraw
        }
        self.rules = rules;
        true
    }

    /// The open row is flat. Each House extra follows its own base or
    /// another extra on that base, even when adjacent bases have equal ranks.
    pub fn is_setup_extra(&self, open: usize) -> bool {
        self.players[0].open.get(open).is_some_and(|c| self.setup_extras.contains(c))
    }

    pub fn can_swap_open(&self, open: usize) -> bool {
        self.setup
            && open < self.players[0].open.len()
            && (!self.setup_stacked || (self.rules == RuleSet::House && !self.is_setup_extra(open) && !self.is_setup_extra(open + 1)))
    }

    pub fn swap_open(&mut self, hand: usize, open: usize) -> bool {
        if !self.can_swap_open(open) || hand >= self.players[0].hand.len() {
            return false;
        }
        let p = &mut self.players[0];
        let (exposed, remembered) = (p.hand[hand], p.open[open]);
        std::mem::swap(&mut p.hand[hand], &mut p.open[open]);
        self.memory.played(0, &[exposed]);
        self.memory.picked_up(0, &[remembered]);
        true
    }

    pub fn can_stack_open(&self, hand: usize, target: usize, open: usize) -> bool {
        if !self.setup {
            return false;
        }
        match self.rules {
            RuleSet::Standard if self.stock.is_empty() || self.players[0].hand.len() <= 1 => return false,
            RuleSet::House if target != 0 => return false,
            _ => {}
        }
        // House can briefly have an empty hand in setup. Its extras will
        // return before the opening rank is selected, even without stock.
        let Some(card) = self.players[0].hand.get(hand) else {
            return false;
        };
        self.players.get(target).and_then(|p| p.open.get(open)).is_some_and(|c| c.rank == card.rank)
    }

    /// Standard stacks are permanent on either side. House stacks are
    /// temporary, on the player's own piles, with the same automatic refill.
    pub fn stack_open(&mut self, hand: usize, target: usize, open: usize) -> bool {
        if !self.can_stack_open(hand, target, open) {
            return false;
        }
        self.setup_stacked = true;
        let card = self.players[0].hand.remove(hand);
        if self.rules == RuleSet::House {
            self.setup_extras.push(card);
        }
        self.memory.played(0, &[card]);
        self.players[target].open.insert(open + 1, card);
        self.refill(0);
        true
    }

    /// A complete face-up pile in the player's flat open row.
    /// Setup-only: each range starts with the base, followed by any extras.
    pub fn setup_pile_range(&self, open: usize) -> Option<std::ops::Range<usize>> {
        if !self.setup || self.rules != RuleSet::House || open >= self.players[0].open.len() {
            return None;
        }
        let mut start = open;
        while start > 0 && self.is_setup_extra(start) {
            start -= 1;
        }
        let mut end = open + 1;
        while self.is_setup_extra(end) {
            end += 1;
        }
        Some(start..end)
    }

    /// The clicked extra plus any cards above it, omitting the base.
    pub fn setup_extra_range(&self, open: usize) -> Option<std::ops::Range<usize>> {
        let pile = self.setup_pile_range(open)?;
        (open > pile.start).then_some(open..pile.end)
    }

    fn replacement_range(&self, hand: usize, open: usize) -> Option<std::ops::Range<usize>> {
        let pile = self.setup_pile_range(open)?;
        let p = &self.players[0];
        (p.hand.get(hand)?.rank != p.open[pile.start].rank).then_some(pile)
    }

    pub fn can_replace_setup_pile(&self, hand: usize, open: usize) -> bool {
        self.replacement_range(hand, open).is_some()
    }

    /// Drop a different rank on any face in a pile. The incoming card is its
    /// new base. The whole old pile returns to hand, without drawing.
    pub fn replace_setup_pile(&mut self, hand: usize, open: usize) -> bool {
        let Some(pile) = self.replacement_range(hand, open) else {
            return false;
        };
        let p = &mut self.players[0];
        let incoming = p.hand.remove(hand);
        let returned: Vec<Card> = p.open.splice(pile, [incoming]).collect();
        self.memory.played(0, &[incoming]);
        self.return_public_setup_cards(returned);
        true
    }

    pub fn can_return_setup_extra(&self, open: usize) -> bool {
        self.setup_extra_range(open).is_some()
    }

    /// Lift an exposed extra and all extras above it. Keep the pile's base,
    /// do not draw, and preserve the identities as public hand knowledge.
    pub fn return_setup_extra(&mut self, open: usize) -> bool {
        let Some(range) = self.setup_extra_range(open) else {
            return false;
        };
        let returned = self.players[0].open.drain(range).collect();
        self.return_public_setup_cards(returned);
        true
    }

    fn return_public_setup_cards(&mut self, returned: Vec<Card>) {
        self.setup_extras.retain(|extra| !returned.contains(extra));
        self.memory.picked_up(0, &returned);
        self.players[0].hand.extend(returned);
    }

    fn setup_extra_destination(&self, from: usize, to: usize) -> Option<(std::ops::Range<usize>, usize)> {
        let source = self.setup_extra_range(from)?;
        let target = self.setup_pile_range(to)?;
        let open = &self.players[0].open;
        if open[from].rank != open[to].rank || target.contains(&from) {
            return None;
        }
        let left_shift = if source.end <= target.start { source.len() } else { 0 };
        Some((source, target.end - left_shift))
    }

    /// Indices refer to the open row before the move. Drop onto any card in a
    /// different own pile of the same rank; append the extras in order.
    pub fn can_move_setup_extra(&self, from: usize, to: usize) -> bool {
        self.setup_extra_destination(from, to).is_some()
    }

    /// Relocation preserves public visibility and draws no card.
    pub fn move_setup_extra(&mut self, from: usize, to: usize) -> bool {
        let Some((source, destination)) = self.setup_extra_destination(from, to) else {
            return false;
        };
        let open = &mut self.players[0].open;
        let extras: Vec<_> = open.drain(source).collect();
        open.splice(destination..destination, extras);
        true
    }

    fn setup_base_merge_target(&self, from: usize, to: usize) -> Option<usize> {
        let source = self.setup_pile_range(from)?;
        let target = self.setup_pile_range(to)?;
        let player = &self.players[0];
        if source.len() != 1 || target.contains(&from) || player.hand.is_empty() || player.open[from].rank != player.open[to].rank {
            return None;
        }
        Some(target.end)
    }

    /// May this lone face-up base move to a different matching House pile?
    /// A hand card must be available to replace it in the same transaction.
    pub fn can_merge_setup_base(&self, from: usize, to: usize) -> bool {
        self.setup_base_merge_target(from, to).is_some()
    }

    /// Replace the moved base with the selected hand card atomically, then
    /// refill its owner's hand to the deal size as stock allows.
    pub fn merge_setup_base(&mut self, from: usize, to: usize, hand: usize) -> bool {
        let Some(destination) = self.setup_base_merge_target(from, to) else {
            return false;
        };
        let player = &mut self.players[0];
        if hand >= player.hand.len() {
            return false;
        }
        let incoming = player.hand.remove(hand);
        let outgoing = std::mem::replace(&mut player.open[from], incoming);
        player.open.insert(destination, outgoing);
        self.setup_extras.push(outgoing);
        self.setup_stacked = true;
        self.memory.played(0, &[incoming]);
        self.refill(0);
        true
    }

    pub fn setup_empty(&self, slot: usize) -> bool {
        slot < self.deal_size.get() && self.empty_slots & (1 << slot) != 0
    }

    pub fn setup_ready(&self) -> bool {
        self.setup && self.empty_slots == 0
    }

    // Only the occupied piles are stored in open. Preserve holes independently
    // of card indices, including when removing the base of a stack.
    pub fn setup_slot(&self, index: usize) -> Option<usize> {
        let base = self.setup_pile_range(index)?.start;
        let ordinal = (0..base).filter(|&i| !self.is_setup_extra(i)).count();
        (0..self.deal_size.get()).filter(|&i| !self.setup_empty(i)).nth(ordinal)
    }

    fn slot_end(&self, slot: usize) -> usize {
        (0..self.players[0].open.len()).find(|&i| self.setup_slot(i) > Some(slot)).unwrap_or(self.players[0].open.len())
    }

    pub fn fill_setup_slot(&mut self, hand: usize, slot: usize) -> bool {
        if !self.setup || !self.setup_empty(slot) || hand >= self.players[0].hand.len() {
            return false;
        }
        let at = self.slot_end(slot);
        let card = self.players[0].hand.remove(hand);
        self.players[0].open.insert(at, card);
        self.empty_slots &= !(1 << slot);
        self.memory.played(0, &[card]);
        if self.setup_ready() {
            self.refill(0);
        }
        true
    }

    /// Move one exposed card to a physical slot, or back to hand.
    pub fn move_setup_card(&mut self, index: usize, target: Option<usize>) -> bool {
        let Some(source) = self.setup_slot(index) else {
            return false;
        };
        if target.is_some_and(|t| t == source || t >= self.deal_size.get()) {
            return false;
        }
        let pile = self.setup_pile_range(index).unwrap();
        let card = self.players[0].open[index];
        if pile.len() == 1 {
            self.empty_slots |= 1 << source;
        } else {
            let promoted = self.players[0].open[if index == pile.start { index + 1 } else { index }];
            self.setup_extras.retain(|&c| c != promoted);
        }
        self.players[0].open.remove(index);
        let Some(slot) = target else {
            self.return_public_setup_cards(vec![card]);
            return true;
        };
        let mut at = self.slot_end(slot);
        if self.setup_empty(slot) {
            self.empty_slots &= !(1 << slot);
        } else if self.players[0].open[at - 1].rank == card.rank {
            self.setup_extras.push(card);
            self.setup_stacked = true;
        } else {
            let old = self.setup_pile_range(at - 1).unwrap();
            at = old.start;
            let returned = self.players[0].open.drain(old).collect();
            self.return_public_setup_cards(returned);
        }
        self.players[0].open.insert(at, card);
        true
    }

    /// Before Standard's first permanent stack, compare the 20 ways to
    /// divide the six movable cards. Prefer fewer swaps on equal draw counts.
    fn prepare_standard_draw(&self) -> Option<SetupStep> {
        let p = &self.players[0];
        if self.setup_stacked || p.open.len() != 3 || p.hand.len() != 3 {
            return None;
        }
        let pool: Vec<_> = p.open.iter().chain(&p.hand).copied().collect();
        let other = &self.players[1].open;
        let mut best = (0, 0);
        let mut chosen = 0b111;
        for mask in (0u8..64).filter(|m| m.count_ones() == 3) {
            let on_table = |i: usize| mask & (1 << i) != 0;
            let matches = (0..6)
                .filter(|&i| {
                    !on_table(i)
                        && (other.iter().any(|c| c.rank == pool[i].rank) || (0..6).any(|j| on_table(j) && pool[j].rank == pool[i].rank))
                })
                .count();
            let score = (matches.min(self.stock.len()), (mask & 7).count_ones());
            if score > best {
                best = score;
                chosen = mask;
            }
        }
        let open = (0..3).find(|i| chosen & (1 << i) == 0)?;
        let hand = (0..3).find(|i| chosen & (8 << i) != 0)?;
        Some(SetupStep::Swap { hand, open })
    }

    fn standard_draw_step(&self) -> Option<SetupStep> {
        if let Some(step) = self.prepare_standard_draw() {
            return Some(step);
        }
        (0..2).find_map(|seat| {
            (0..self.players[0].hand.len()).find_map(|hand| {
                (0..self.players[seat].open.len()).find(|&o| self.can_stack_open(hand, seat, o)).map(|open| SetupStep::Stack {
                    hand,
                    seat,
                    open,
                })
            })
        })
    }

    pub fn auto_draw_setup(&mut self) -> Option<usize> {
        if !self.setup {
            return None;
        }
        let before = self.stock.len();
        let mut run = AutoDraw::default();
        while let Some(step) = run.next_step(self) {
            let applied = match step {
                SetupStep::Fill { hand, slot } => self.fill_setup_slot(hand, slot),
                SetupStep::Swap { hand, open } => self.swap_open(hand, open),
                SetupStep::Stack { hand, seat, open } => self.stack_open(hand, seat, open),
                SetupStep::Return { open } => self.move_setup_card(open, None),
            };
            assert!(applied);
        }
        Some(before - self.stock.len())
    }

    pub fn start(&mut self) {
        if !self.setup_ready() {
            return;
        }
        // Return only additions, not equal-rank base cards. This public
        // transfer does not draw from stock or count as a play/pickup turn.
        if !self.setup_extras.is_empty() {
            let p = &mut self.players[0];
            p.open.retain(|card| !self.setup_extras.contains(card));
            self.memory.picked_up(0, &self.setup_extras);
            p.hand.append(&mut self.setup_extras);
        }
        let opener = self
            .players
            .iter()
            .enumerate()
            .flat_map(|(i, p)| p.hand.iter().map(move |c| (c.rank, i)))
            .filter(|&(rank, _)| rank != Rank::Two)
            .min()
            .or_else(|| self.players.iter().position(|p| !p.hand.is_empty()).map(|i| (Rank::Two, i)));
        if let Some((rank, i)) = opener {
            self.turn = i;
            self.forced_lead = Some(rank);
        }
        self.setup = false;
        self.record_endgame_position();
    }

    pub fn zone(&self) -> Zone {
        let p = &self.players[self.turn];
        if !p.hand.is_empty() {
            Zone::Hand
        } else if !p.open.is_empty() {
            Zone::Open
        } else {
            Zone::Hidden
        }
    }

    pub fn discarded_count(&self) -> usize {
        self.discarded.len()
    }

    /// Completed draws have a reason. Reading the result (e.g.
    /// each frame or during bot evaluation) never counts another occurrence.
    pub fn draw_reason(&self) -> Option<DrawReason> {
        if self.winner.is_some() {
            return None;
        }
        if self.rules == RuleSet::House
            && self.discarded.len() >= 40
            && self.discarded.iter().filter(|c| self.rules.can_finish_with(c.rank)).count() == 40
        {
            return Some(DrawReason::NoFinishers);
        }
        self.repetitions.is_draw().then_some(DrawReason::ThreefoldRepetition)
    }

    pub fn is_draw(&self) -> bool {
        self.draw_reason().is_some()
    }

    pub fn is_finished(&self) -> bool {
        self.winner.is_some() || self.is_draw()
    }

    // Before a visible play, subtract its group size. A blind card has
    // already left its zone at reveal time, so then subtract nothing.
    fn finish_allowed(&self, rank: Rank, leaving: usize) -> bool {
        let p = &self.players[self.turn];
        self.rules.can_finish_with(rank) || !self.stock.is_empty() || p.hand.len() + p.open.len() + p.hidden.len() > leaving
    }

    fn accepts(&self, rank: Rank) -> bool {
        if let Some(first) = self.forced_lead {
            return rank == first;
        }
        plays_on(rank, self.pile.last().map(|card| card.rank))
    }

    pub fn can_play(&self, index: usize) -> bool {
        if self.setup || self.is_finished() {
            return false;
        }
        let p = &self.players[self.turn];
        match self.zone() {
            // A blind reveal is a legal action regardless of the hidden value.
            Zone::Hidden => index < p.hidden.len(),
            zone => p.row(zone).get(index).is_some_and(|c| self.accepts(c.rank) && self.finish_allowed(c.rank, 1)),
        }
    }

    fn visible_cards(&self) -> Option<&[Card]> {
        if self.setup || self.is_finished() {
            return None;
        }
        let zone = self.zone();
        (zone != Zone::Hidden).then(|| self.players[self.turn].row(zone))
    }

    /// The two possible rank spans are 2..=9 and J..=A: at most 24 runs.
    /// No step may skip a ten, wrap, or repeat a rank. The pile tests the
    /// start only; the highest card is the last card of this atomic play.
    fn runs(&self) -> Vec<(Rank, Rank)> {
        let mut runs = Vec::new();
        if self.rules != RuleSet::House {
            return runs;
        }
        let Some(cards) = self.visible_cards() else {
            return runs;
        };
        let mut present = [false; Rank::COUNT];
        for card in cards {
            present[card.rank.index()] = true;
        }
        for low in Rank::ALL {
            if !self.accepts(low) {
                continue;
            }
            for (i, high) in std::iter::successors(Some(low), |rank| rank.successor()).enumerate() {
                if high == Rank::Ten || !present[high.index()] {
                    break;
                }
                if i >= 2 && self.finish_allowed(high, i + 1) {
                    runs.push((low, high));
                }
            }
        }
        runs
    }

    /// Support out-of-order marking, including cards that are not playable
    /// alone (3 and 4 can follow a 2 even against an ace).
    pub fn can_mark_run(&self, indices: &[usize]) -> bool {
        if self.rules != RuleSet::House || indices.is_empty() || indices.len() > 8 {
            return false;
        }
        let Some(cards) = self.visible_cards() else {
            return false;
        };
        let mut seen = [false; Rank::COUNT];
        for &i in indices {
            let Some(card) = cards.get(i) else {
                return false;
            };
            if std::mem::replace(&mut seen[card.rank.index()], true) {
                return false;
            }
        }
        self.runs().iter().any(|&(low, high)| indices.iter().all(|&i| (low..=high).contains(&cards[i].rank)))
    }

    /// Validate a concrete visible selection and identify the physical card
    /// that will be on top. Neither mark order nor hand sorting affects it.
    pub fn selected_top(&self, indices: &[usize]) -> Option<usize> {
        if indices.is_empty() || indices.len() > 8 {
            return None;
        }
        let cards = self.visible_cards()?;
        let first = *indices.iter().min()?;
        let rank = cards.get(first)?.rank;
        let mut top = first;
        let mut low = rank;
        for (pos, &i) in indices.iter().enumerate() {
            let card = cards.get(i)?;
            if indices[..pos].contains(&i) {
                return None;
            }
            if card.rank > cards[top].rank {
                top = i;
            }
            low = low.min(card.rank);
        }
        if low == cards[top].rank {
            return (indices.len() <= 4 && self.accepts(rank) && self.finish_allowed(rank, indices.len())).then_some(first);
        }
        // A partial selection may fit inside a longer legal run even
        // when its own lowest rank cannot start. A play must match the
        // exact interval, not merely be extendable to one.
        let high = cards[top].rank;
        let complete = indices.len() == low.through(high).len()
            && indices.iter().enumerate().all(|(i, &slot)| indices[..i].iter().all(|&other| cards[other].rank != cards[slot].rank));
        (complete && self.runs().contains(&(low, high))).then_some(top)
    }

    fn refill(&mut self, player: usize) {
        let target = self.deal_size.get();
        if self.players[player].hand.len() < target && !self.stock.is_empty() {
            self.retain_inferred_opponent_hand(player);
        }
        while self.players[player].hand.len() < target {
            let Some(card) = self.stock.pop() else {
                break;
            };
            self.players[player].hand.push(card);
            self.memory.refilled(player);
        }
    }

    fn next_player(&mut self) {
        self.stock_relead = false;
        self.turn = (self.turn + 1) % self.players.len();
    }

    fn resolve_legal(&mut self, cards: Vec<Card>) {
        let rank = cards.last().expect("a legal play is nonempty").rank;
        self.last_card = cards.last().copied();
        self.memory.played(self.turn, &cards);
        self.pile.extend(cards);
        self.forced_lead = None;
        let clear = if rank == Rank::Ten {
            Some(ClearReason::Ten)
        } else if self.pile.iter().rev().take_while(|c| c.rank == rank).take(4).count() == 4 {
            Some(ClearReason::FourOfAKind)
        } else {
            None
        };
        if let Some(reason) = clear {
            self.record_public(PublicEvent::Cleared { seat: self.turn, reason, count: self.pile.len() });
            self.discarded.append(&mut self.pile);
        }
        self.refill(self.turn);
        self.stock_relead = clear.is_some() && self.rules == RuleSet::House && !self.stock.is_empty();
        let p = &self.players[self.turn];
        if p.hand.is_empty() && p.open.is_empty() && p.hidden.is_empty() {
            self.winner = Some(self.turn);
        } else if clear.is_none() {
            self.next_player();
        }
        self.record_endgame_position();
    }

    fn take_pile(&mut self) {
        self.record_public(PublicEvent::PickedUp { seat: self.turn, cards: self.pile.clone() });
        self.memory.picked_up(self.turn, &self.pile);
        self.players[self.turn].hand.append(&mut self.pile);
        self.next_player();
        self.stock_relead = self.rules == RuleSet::House && !self.stock.is_empty();
        self.record_endgame_position();
    }

    fn accepts_reveal(&self, rank: Rank, from: RevealSource) -> bool {
        // Only a stock reveal can bypass the opening hand-rank requirement.
        // On the empty opening pile every rank is playable.
        (self.accepts(rank) || (from == RevealSource::Stock && self.can_lead_from_stock())) && self.finish_allowed(rank, 0)
    }

    fn reveal(&mut self, card: Card, from: RevealSource) {
        let accepted = self.accepts_reveal(card.rank, from);
        self.record_public(PublicEvent::Revealed { seat: self.turn, from, card, accepted });
        if accepted {
            self.resolve_legal(vec![card]);
        } else {
            self.last_card = Some(card);
            self.pile.push(card);
            self.take_pile();
        }
    }

    pub fn play(&mut self, indices: &[usize]) -> bool {
        if indices.is_empty() || self.setup || self.is_finished() {
            return false;
        }
        let zone = self.zone();
        if zone == Zone::Hidden {
            if indices.len() != 1 || !self.can_play(indices[0]) {
                return false;
            }
            let card = self.players[self.turn].hidden.remove(indices[0]);
            self.reveal(card, RevealSource::Blind);
            return true;
        }
        if self.selected_top(indices).is_none() {
            return false;
        }
        let mut sorted = indices.to_vec();
        sorted.sort_unstable();
        let source = if zone == Zone::Hand { &mut self.players[self.turn].hand } else { &mut self.players[self.turn].open };
        let mut cards: Vec<Card> = sorted.into_iter().rev().map(|i| source.remove(i)).collect();
        // Stable sort preserves the original same-rank removal/face order.
        cards.sort_by_key(|card| card.rank);
        let from = if zone == Zone::Hand { VisibleZone::Hand } else { VisibleZone::Open };
        self.record_public(PublicEvent::Played { seat: self.turn, from, cards: cards.clone() });
        self.resolve_legal(cards);
        true
    }

    fn has_visible_play(&self) -> bool {
        let zone = self.zone();
        zone != Zone::Hidden && (0..self.players[self.turn].row(zone).len()).any(|i| self.can_play(i))
    }

    /// A lone forbidden finisher cannot be played and there is no pile
    /// to take. Let the other seat lead instead of trapping this seat.
    pub fn can_pass(&self) -> bool {
        self.rules == RuleSet::House
            && !self.setup
            && !self.is_finished()
            && self.stock.is_empty()
            && self.pile.is_empty()
            && self.forced_lead.is_none()
            && self.zone() != Zone::Hidden
            && !self.has_visible_play()
    }

    pub fn pass(&mut self) -> bool {
        if !self.can_pass() {
            return false;
        }
        self.record_public(PublicEvent::Passed { seat: self.turn });
        self.last_card = None;
        self.next_player();
        self.record_endgame_position();
        true
    }

    pub fn can_pickup(&self) -> bool {
        !self.setup
            && !self.is_finished()
            && !self.pile.is_empty()
            && self.zone() != Zone::Hidden
            && (!self.rules.requires_blocked_play() || !self.has_visible_play())
    }

    fn can_lead_from_stock(&self) -> bool {
        self.rules == RuleSet::House && self.pile.is_empty() && (self.forced_lead.is_some() || self.stock_relead)
    }

    pub fn can_gamble(&self) -> bool {
        !self.setup
            && !self.is_finished()
            && self.zone() == Zone::Hand
            && !self.stock.is_empty()
            && (self.can_lead_from_stock() || self.can_pickup())
    }

    /// Would each rank (two through ace) play rather than force a pickup?
    /// Only available to the acting seat when a stock draw is legal.
    pub fn gamble_outcomes(&self, seat: usize) -> Option<[bool; Rank::COUNT]> {
        if seat != self.turn || !self.can_gamble() {
            return None;
        }
        // A gamble leaves the player's hand intact, so even the last stock
        // card cannot be a forbidden finisher. No hidden value is needed.
        Some(Rank::ALL.map(|rank| self.accepts_reveal(rank, RevealSource::Stock)))
    }

    pub fn pickup(&mut self) -> bool {
        if !self.can_pickup() {
            return false;
        }
        self.remember_forced_no_play();
        self.last_card = None;
        self.take_pile();
        true
    }

    pub fn gamble(&mut self) -> bool {
        if !self.can_gamble() {
            return false;
        }
        self.remember_forced_no_play();
        let card = self.stock.pop().unwrap();
        self.reveal(card, RevealSource::Stock);
        true
    }

    /// Apply one seeded default-policy turn and return its verified action.
    /// The desktop uses this result, not guesses about the policy's intent.
    pub fn try_bot_turn(&mut self) -> Result<bot::Action, bot::BotTurnError> {
        let mut policy = HeuristicBot::new(self.rng);
        let action = self.bot_turn_with(&mut policy)?;
        self.rng = policy.rng;
        Ok(action)
    }

    /// Compatibility for simulations that only need success or failure.
    pub fn bot_turn(&mut self) -> bool {
        self.try_bot_turn().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }
    fn fixture() -> Game {
        let mut g = Game::new(0);
        g.setup = false;
        g.stock.clear();
        for p in &mut g.players {
            p.hand.clear();
            p.open.clear();
            p.hidden.clear();
        }
        g.players[0].hidden.push(c(5, 0));
        g
    }

    fn assert_complete_deck(g: &Game) {
        let cards: Vec<_> = g
            .players
            .iter()
            .flat_map(|p| p.hand.iter().chain(&p.open).chain(&p.hidden))
            .chain(&g.stock)
            .chain(&g.pile)
            .chain(&g.discarded)
            .copied()
            .collect();
        assert_eq!(cards.len(), 52);
        assert_eq!(cards.into_iter().collect::<HashSet<_>>().len(), 52);
    }

    #[test]
    fn house_deal_sizes_change_all_three_rows_and_refill_both_seats() {
        assert!(DealSize::new(0).is_none());
        assert!(DealSize::new(9).is_none());
        for size in DealSize::ALL {
            let n = size.get();
            let standard = Game::with_rules(77, RuleSet::Standard, size);
            assert_eq!(format!("{standard:?}"), format!("{:?}", Game::new(77)));
            for seat in 0..2 {
                let mut g = (0..256)
                    .map(|seed| Game::with_rules(seed, RuleSet::House, size))
                    .find(|deal| {
                        let mut started = deal.clone();
                        started.start();
                        started.turn == seat
                    })
                    .unwrap();
                assert_eq!(g.deal_size(), size);
                assert!(g.players.iter().all(|p| [p.hand.len(), p.open.len(), p.hidden.len()] == [n; 3]));
                assert_eq!(g.stock.len(), 52 - 6 * n);
                let knowledge = g.card_knowledge(seat).unwrap();
                assert_eq!(knowledge.hidden_count, [n; 2]);
                assert_eq!(knowledge.unknown_opponent_hand, n);
                assert!(knowledge.known_opponent_hand.is_empty());
                assert_eq!(knowledge.stock_count, 52 - 6 * n);
                assert_complete_deck(&g);
                if n != 3 {
                    assert!(!g.set_rules(RuleSet::Standard));
                }
                g.start();
                let opening = g.forced_lead.unwrap();
                let slot = g.players[seat].hand.iter().position(|c| c.rank == opening).unwrap();
                let drawn = g.stock.last().copied().unwrap();
                assert!(g.can_play(slot) && g.play(&[slot]));
                assert_eq!(g.players[seat].hand.len(), n);
                assert_eq!(g.players[seat].hand.last().copied(), Some(drawn));
                assert_complete_deck(&g);
            }
        }
    }

    #[test]
    fn setup_matches_can_use_and_exceed_the_custom_refill_target_without_losing_cards() {
        for size in DealSize::ALL {
            let n = size.get();
            let mut g = (0..1024)
                .map(|seed| Game::with_rules(seed, RuleSet::House, size))
                .find(|g| g.players[0].hand.iter().any(|h| g.players[0].open.iter().any(|o| o.rank == h.rank)))
                .unwrap();
            let hand = g.players[0].hand.iter().position(|h| g.players[0].open.iter().any(|o| o.rank == h.rank)).unwrap();
            let face = g.players[0].hand[hand];
            let base = g.players[0].open.clone();
            let open = base.iter().position(|c| c.rank == face.rank).unwrap();
            let drawn = *g.stock.last().unwrap();
            assert!(g.stack_open(hand, 0, open));
            assert_eq!(g.players[0].hand.len(), n);
            assert_eq!(g.players[0].hand.last(), Some(&drawn));
            assert_eq!(g.stock.len(), 51 - 6 * n);
            assert!(g.card_knowledge(1).unwrap().known_opponent_hand.is_empty());
            assert_complete_deck(&g);
            assert!(g.return_setup_extra(open + 1));
            assert_eq!(g.players[0].hand.len(), n + 1);
            assert!(g.stack_open(n, 0, open));
            assert_eq!(g.stock.len(), 51 - 6 * n); // not below target; don't draw
            g.start();
            assert_eq!(g.players[0].open, base);
            assert_eq!(g.players[0].hand.len(), n + 1);
            assert_eq!(g.stock.len(), 51 - 6 * n);
            assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [face]);
            assert_complete_deck(&g);
        }
    }

    #[test]
    fn standard_auto_draw_keeps_permanent_stacks_and_respects_locked_swaps() {
        let mut both = false;
        for seed in 0..200 {
            let mut g = Game::new(seed);
            let stock = g.stock.len();
            let draws = g.auto_draw_setup().unwrap();
            assert_eq!(g.stock.len() + draws, stock);
            assert_eq!(g.players[0].hand.len(), 3);
            assert_eq!(g.players[0].open.len() + g.players[1].open.len(), 6 + draws);
            both |= g.players.iter().all(|p| p.open.len() > 3);
            if draws > 0 {
                assert!(!g.can_swap_open(0));
            }
            let rows = g.players.clone().map(|p| p.open);
            assert_eq!(g.auto_draw_setup(), Some(0));
            g.start();
            assert_eq!(g.players.clone().map(|p| p.open), rows);
            assert!(g.auto_draw_setup().is_none());
            assert_complete_deck(&g);
        }
        assert!(both);
    }

    #[test]
    fn auto_draw_conserves_cards_and_requires_all_slots() {
        for n in 1..=8 {
            for seed in 0..100 {
                let mut g = Game::with_rules(seed, RuleSet::House, DealSize::new(n).unwrap());
                let stock = g.stock.len();
                let open = g.players[0].open.clone();
                let drawn = g.auto_draw_setup().unwrap();
                assert_eq!(stock - drawn, g.stock.len());
                assert_eq!(g.players[0].hand.len(), 2 * n as usize + drawn);
                assert!(g.players[0].open.is_empty());
                assert_eq!(g.auto_draw_setup(), Some(0));
                let known = g.card_knowledge(1).unwrap().known_opponent_hand;
                assert!(open.iter().all(|c| known.contains(c)));
                for slot in (0..n as usize).rev() {
                    g.start();
                    assert!(g.setup);
                    assert!(g.fill_setup_slot(0, slot));
                    assert!(!g.fill_setup_slot(0, slot));
                }
                g.start();
                assert!(!g.setup);
                assert_eq!(g.stock.len(), stock - drawn);
                assert_complete_deck(&g);
            }
        }
    }

    #[test]
    fn house_one_card_setup_can_stack_with_an_empty_stock() {
        let mut g = (0..1024)
            .map(|seed| Game::with_rules(seed, RuleSet::House, DealSize::new(1).unwrap()))
            .find(|g| g.players[0].hand[0].rank == g.players[0].open[0].rank)
            .unwrap();
        let base = g.players[0].open[0];
        let hand = g.players[0].hand[0];
        g.discarded.append(&mut g.stock);
        assert!(g.stack_open(0, 0, 0));
        assert!(g.players[0].hand.is_empty());
        g.start();
        assert_eq!(g.players[0].open, [base]);
        assert_eq!(g.players[0].hand, [hand]);
        assert_complete_deck(&g);
    }

    #[test]
    fn observed_setup_records_only_cards_that_were_public_and_then_withdrawn() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            for size in DealSize::ALL {
                for seed in 0..64 {
                    let legacy = Game::with_rules(seed, rules, size);
                    let mut public = Game::with_observed_setup(seed, rules, size);
                    assert!(legacy.public_bot_setup().is_none());
                    assert!(legacy.card_knowledge(0).unwrap().known_opponent_hand.is_empty());
                    assert_eq!(legacy.stock, public.stock);
                    assert_eq!(legacy.rng, public.rng);
                    for i in [0, 1] {
                        assert_eq!(legacy.players[i].hand, public.players[i].hand);
                        assert_eq!(legacy.players[i].open, public.players[i].open);
                        assert_eq!(legacy.players[i].hidden, public.players[i].hidden);
                    }
                    let trace = public.public_bot_setup().unwrap();
                    let mut open = trace.initial_open.clone();
                    let mut former = Vec::new();
                    for swap in &trace.swaps {
                        assert_eq!(open[swap.slot], swap.outgoing);
                        assert!(public.players[1].hand.contains(&swap.outgoing));
                        assert!(!open.contains(&swap.incoming));
                        open[swap.slot] = swap.incoming;
                        former.push(swap.outgoing);
                    }
                    for (&card, &slot) in open.iter().zip(&trace.final_slots) {
                        assert_eq!(public.players[1].open[slot], card);
                    }
                    former.sort_unstable_by_key(|card| card.deck_index());
                    let knowledge = public.card_knowledge(0).unwrap();
                    let mut known = knowledge.known_opponent_hand;
                    known.sort_unstable_by_key(|card| card.deck_index());
                    assert_eq!(known, former);
                    assert_eq!(knowledge.unknown_opponent_hand + known.len(), public.deal_size().get());
                    assert!(public.card_knowledge(1).unwrap().known_opponent_hand.is_empty());
                    public.setup = false;
                    public.turn = 1;
                    if let Some(first) = former.first() {
                        let slot = public.players[1].hand.iter().position(|c| c == first).unwrap();
                        assert!(public.play(&[slot]));
                        assert!(!public.card_knowledge(0).unwrap().known_opponent_hand.contains(first));
                    }
                }
            }
        }
    }

    #[test]
    fn seeded_deal_and_card_conservation_through_full_games() {
        for seed in 0..64 {
            let mut g = Game::new(seed);
            assert_eq!(g.stock.len(), 34);
            assert!(g.players.iter().all(|p| p.hand.len() == 3 && p.open.len() == 3 && p.hidden.len() == 3));
            assert!(g.swap_open(0, 0));
            assert!(!g.swap_open(3, 0));
            assert!(!g.play(&[0]));
            g.start();
            assert!(!g.swap_open(0, 0));
            for _ in 0..50_000 {
                let all: Vec<_> = g
                    .stock
                    .iter()
                    .chain(&g.pile)
                    .chain(&g.discarded)
                    .chain(g.players.iter().flat_map(|p| p.hand.iter().chain(&p.open).chain(&p.hidden)))
                    .collect();
                assert_eq!(all.len(), 52);
                assert_eq!(all.iter().copied().collect::<HashSet<_>>().len(), 52);
                if g.winner.is_some() {
                    break;
                }
                assert!(g.bot_turn(), "stuck on seed {seed}: {g:?}");
            }
            assert!(g.winner.is_some(), "no winner on seed {seed}");
        }
    }

    #[test]
    fn two_passes_ten_clears_and_same_player_leads() {
        let mut g = fixture();
        g.pile = vec![c(14, 0)];
        g.players[0].hand = vec![c(2, 0)];
        g.players[0].hand.push(c(10, 0));
        g.players[0].hand.push(c(6, 0));
        g.players[1].hand = vec![c(3, 0), c(5, 1)];
        assert!(g.play(&[0]));
        assert_eq!(g.turn, 1);
        assert_eq!(g.pile, vec![c(14, 0), c(2, 0)]);
        assert!(g.play(&[0]));
        assert_eq!(g.turn, 0);
        assert!(g.play(&[0]));
        assert_eq!(g.turn, 0);
        assert!(g.pile.is_empty());
        assert_eq!(g.discarded_count(), 4);
        assert_eq!(g.last_card, Some(c(10, 0)));
    }

    #[test]
    fn four_contiguous_burn_and_bad_selections_are_atomic() {
        let mut g = fixture();
        g.pile = vec![c(13, 0), c(13, 1)];
        g.players[0].hand = vec![c(13, 2), c(13, 3), c(8, 0)];
        assert!(!g.play(&[0, 0]));
        assert!(!g.play(&[2, 0]));
        assert!(!g.play(&[0, 4]));
        assert_eq!(g.players[0].hand.len(), 3);
        assert_eq!(g.pile.len(), 2);
        assert!(g.play(&[1, 0]));
        assert_eq!(g.turn, 0);
        assert_eq!(g.discarded_count(), 4);
        let mut g = fixture();
        g.pile = vec![c(13, 0), c(2, 0), c(13, 1), c(13, 2)];
        g.players[0].hand = vec![c(13, 3)];
        assert!(g.play(&[0]));
        assert_eq!(g.pile.len(), 5);
        assert_eq!(g.turn, 1);
    }

    #[test]
    fn house_keeps_opening_reserve_and_end_guards() {
        let mut g = Game::new(42);
        assert_eq!(g.rules(), RuleSet::Standard);
        assert!(g.set_rules(RuleSet::House));
        assert!(g.legal_actions().is_empty());
        g.start();
        assert!(!g.set_rules(RuleSet::Standard));
        assert_eq!(g.rules(), RuleSet::House);
        assert!(g.can_gamble() && !g.pickup()); // stock is optional; the hand lead is still forced
        assert!(g.legal_actions().contains(&bot::Action::Gamble));

        let mut g = fixture();
        g.rules = RuleSet::House;
        g.pile = vec![c(6, 0)];
        assert!(!g.pickup() && !g.gamble()); // a hidden card must still be turned
        g.players[0].open.push(c(7, 0));
        assert!(g.can_play(0) && !g.can_gamble());
        assert!(g.pickup());
        assert_eq!(g.players[0].hand, [c(6, 0)]);
        assert_eq!(g.players[0].open, [c(7, 0)]);
        assert_eq!(g.turn, 1);
        g.turn = 0;
        g.pile.push(c(4, 0));
        assert!(g.can_pickup() && !g.can_gamble()); // empty stock
        g.stock.push(c(8, 0));
        g.winner = Some(1);
        assert!(!g.pickup() && !g.gamble());
    }

    #[test]
    fn forbidden_finishes_are_filtered_for_singles_and_sets_not_partial_plays() {
        for rank in [Rank::Two, Rank::Ten, Rank::Ace] {
            for open in [false, true] {
                let mut g = fixture();
                g.players[0].hidden.clear();
                let pair = vec![Card::new(rank, Suit::Spades), Card::new(rank, Suit::Hearts)];
                if open {
                    g.players[0].open = pair;
                } else {
                    g.players[0].hand = pair;
                }
                let mut standard = g.clone();
                assert!(standard.play(&[0, 1]));
                assert_eq!(standard.winner, Some(0));
                g.rules = RuleSet::House;
                assert_eq!(g.legal_actions().len(), 2); // both singletons, no pair
                assert!(!g.play(&[0, 1]));
                assert!(g.play(&[0]));
                assert!(g.winner.is_none());
                g.turn = 0;
                assert!(!g.can_play(0) && !g.play(&[0]));
                if rank == Rank::Ten {
                    assert_eq!(g.legal_actions(), [bot::Action::Pass]);
                    assert!(g.bot_turn());
                    assert!(matches!(g.history.back(), Some(PublicEvent::Passed { seat: 0 })));
                } else {
                    assert_eq!(g.legal_actions(), [bot::Action::PickUp]);
                    assert!(!g.pass() && g.pickup());
                }
                assert_eq!(g.turn, 1);
            }
        }
    }

    #[test]
    fn forced_final_reveal_does_not_leak_or_clear_a_forbidden_card() {
        for rank in [Rank::Two, Rank::Ten, Rank::Ace] {
            for pile in [vec![], vec![c(3, 0)]] {
                let mut g = fixture();
                g.rules = RuleSet::House;
                g.pile = pile.clone();
                let mut ordinary = g.clone();
                let card = Card::new(rank, Suit::Spades);
                g.players[0].hidden[0] = card;
                assert_eq!(g.observation(), ordinary.observation());
                assert!(ordinary.play(&[0]));
                assert_eq!(ordinary.winner, Some(0));
                assert!(g.play(&[0]));
                assert_eq!(g.winner, None);
                assert!(g.pile.is_empty() && g.discarded.is_empty());
                assert_eq!(g.turn, 1);
                let mut returned = pile;
                returned.push(card);
                assert_eq!(g.players[0].hand, returned);
                assert!(matches!(g.history.front(), Some(PublicEvent::Revealed { accepted: false, .. })));
                assert!(matches!(g.history.back(), Some(PublicEvent::PickedUp { .. })));
            }
        }
    }

    #[test]
    fn house_specials_before_a_refill_or_reserve_are_not_final() {
        let mut g = fixture();
        g.rules = RuleSet::House;
        g.players[0].hand.push(c(10, 0));
        assert!(g.play(&[0])); // hidden card remains
        g.players[0].hidden.clear();
        g.players[0].hand.push(c(10, 1));
        g.stock.push(c(2, 0));
        assert!(g.play(&[0])); // refill remains
        assert_eq!(g.players[0].hand, [c(2, 0)]);
        g.stock.push(c(14, 0));
        g.pile.push(c(5, 0));
        assert!(g.gamble()); // even the final stock card leaves a hand
        assert_eq!(g.winner, None);
        assert_eq!(g.pile.last(), Some(&c(14, 0)));
    }

    #[test]
    fn clearing_all_ordinary_cards_is_an_immediate_house_draw() {
        let mut g = fixture();
        g.rules = RuleSet::House;
        g.discarded = Rank::ALL
            .into_iter()
            .filter(|&rank| g.rules.can_finish_with(rank))
            .flat_map(|rank| Suit::ALL.map(|suit| Card::new(rank, suit)))
            .collect();
        let last = g.discarded.pop().unwrap();
        g.players[0].hidden = vec![c(14, 0)];
        g.players[1].hidden = vec![c(2, 0)];
        g.pile.push(last);
        g.players[0].hand.push(c(10, 0));
        assert!(!g.is_finished() && !g.can_pass());
        assert!(g.play(&[0]));
        assert_eq!(g.draw_reason(), Some(DrawReason::NoFinishers));
        assert!(g.is_draw() && g.winner.is_none());
        assert!(g.legal_actions().is_empty() && !g.play(&[0]));
        assert_eq!(g.observation().phase, bot::Phase::Finished);
        g.rules = RuleSet::Standard;
        assert!(!g.is_finished());
    }

    #[test]
    fn ten_and_ace_against_a_two_ends_after_clearing_last_ordinary_card() {
        let mut g = fixture();
        g.rules = RuleSet::House;
        g.players[0].hidden.clear();
        g.players[0].hand = vec![c(10, 0), c(14, 0)];
        g.players[1].hand = vec![c(2, 0)];
        g.pile = vec![c(3, 0)];
        let live = [c(10, 0), c(14, 0), c(2, 0), c(3, 0)];
        g.discarded = (2..=14).flat_map(|r| (0..4).map(move |s| c(r, s))).filter(|card| !live.contains(card)).collect();
        assert_eq!(g.discarded_count(), 48);
        assert!(g.play(&[0]));
        assert_eq!(g.turn, 0);
        assert_eq!(g.players[0].hand, [c(14, 0)]);
        assert_eq!(g.players[1].hand, [c(2, 0)]);
        assert!(g.is_draw() && g.is_finished() && g.winner.is_none());
        assert!(g.legal_actions().is_empty() && !g.pass() && !g.bot_turn());
    }

    #[test]
    fn house_bot_play_never_runs_out_of_options_or_wins_on_a_forbidden_rank() {
        for seed in 0..64 {
            let mut g = Game::new(seed);
            assert!(g.set_rules(RuleSet::House));
            g.start();
            for _ in 0..500 {
                if g.is_finished() {
                    break;
                }
                assert!(g.bot_turn(), "no choice on seed {seed}: {g:?}");
            }
            if g.winner.is_some() {
                assert!(g.rules.can_finish_with(g.last_card.unwrap().rank));
            }
            // Voluntary actions permit repetition; a live game must
            // still offer a move even if the policies have not won yet.
            assert_eq!(g.is_finished(), g.legal_actions().is_empty());
        }
    }

    #[test]
    fn house_runs_order_the_public_cards_and_only_test_the_lowest_against_the_pile() {
        let mut g = fixture();
        g.players[0].hand = vec![c(4, 1), c(2, 0), c(3, 3), c(3, 1)];
        g.pile = vec![c(14, 0)];
        assert!(!g.play(&[0, 1, 2]));
        g.rules = RuleSet::House;
        assert!(!g.can_play(0) && !g.can_play(2));
        assert!(g.can_mark_run(&[0, 2]));
        assert_eq!(g.selected_top(&[1, 3, 0]), Some(0));
        assert!(g.play(&[1, 3, 0]));
        assert_eq!(g.pile, [c(14, 0), c(2, 0), c(3, 1), c(4, 1)]);
        assert_eq!(g.players[0].hand, [c(3, 3)]);
        assert_eq!(g.last_card, Some(c(4, 1)));
        assert_eq!(g.turn, 1);
        assert!(matches!(g.history.back(), Some(PublicEvent::Played { cards, .. })
            if cards == &g.pile[1..]));
    }

    #[test]
    fn a_markable_subrange_cannot_skip_the_required_start_card() {
        for forced in [false, true] {
            let mut g = fixture();
            g.rules = RuleSet::House;
            g.players[0].hand = vec![c(2, 0), c(3, 0), c(4, 0), c(5, 0), c(6, 0)];
            let (blocked, allowed) = if forced {
                g.forced_lead = Some(Rank::Three);
                ([2, 3, 4], [1, 2, 3]) // 4-5-6 cannot skip the opening 3
            } else {
                g.pile = vec![c(14, 0)];
                ([1, 2, 3], [0, 1, 2]) // 3-4-5 cannot beat an ace without the 2
            };
            assert!(g.can_mark_run(&blocked));
            assert_eq!(g.selected_top(&blocked), None);
            let before = format!("{g:?}");
            let proposal = bot::Action::Play { from: VisibleZone::Hand, slots: blocked.to_vec() };
            assert!(!g.legal_actions().contains(&proposal));
            assert!(!g.apply_action(&proposal));
            assert_eq!(before, format!("{g:?}"));
            assert!(g.play(&allowed));
        }
    }

    #[test]
    fn straight_rejections_are_atomic_and_ace_cannot_go_out() {
        for ranks in [&[8, 9, 10][..], &[8, 9, 11], &[11, 12], &[4, 5, 5, 6], &[2, 3, 5], &[14, 2, 3], &[11, 12, 13, 14]] {
            let mut g = fixture();
            g.rules = RuleSet::House;
            g.players[0].hidden.clear();
            g.players[0].hand = ranks.iter().enumerate().map(|(i, &r)| c(r, i as u8)).collect();
            let before = format!("{g:?}");
            assert!(!g.play(&(0..ranks.len()).collect::<Vec<_>>()));
            assert_eq!(before, format!("{g:?}"));
        }
        let mut g = fixture();
        g.rules = RuleSet::House;
        g.players[0].open = vec![c(14, 0), c(11, 2), c(13, 2), c(12, 3)];
        g.pile = vec![c(12, 0)];
        assert!(!g.play(&[1, 2, 3]));
        g.pile.clear();
        assert!(g.clone().play(&[0, 1, 2, 3])); // hidden card remains
        g.players[0].hidden.clear();
        assert!(!g.play(&[0, 1, 2, 3]));
        g.players[0].open.remove(0);
        assert!(g.play(&[1, 0, 2]));
        assert_eq!(g.winner, Some(0));
        assert_eq!(g.last_card, Some(c(13, 2)));
    }

    #[test]
    fn house_can_open_from_stock_with_every_rank_for_either_seat() {
        for seat in 0..2 {
            for rank in Rank::ALL {
                let mut g = (0..256)
                    .map(Game::new)
                    .find(|g| {
                        let mut deal = g.clone();
                        deal.start();
                        deal.turn == seat && g.stock.iter().any(|c| c.rank == rank)
                    })
                    .unwrap();
                let top_idx = g.stock.iter().position(|c| c.rank == rank).unwrap();
                let stock_last = g.stock.len() - 1;
                g.stock.swap(top_idx, stock_last);
                let top = g.stock[stock_last];
                let hand = g.players[seat].hand.clone();
                let mut standard = g.clone();
                standard.start();
                assert!(!standard.can_gamble() && !standard.gamble());
                assert_eq!(standard.gamble_outcomes(seat), None);

                assert!(g.set_rules(RuleSet::House));
                assert!(!g.gamble() && !g.can_gamble()); // setup
                g.start();
                assert_eq!((g.turn, g.forced_lead), (seat, standard.forced_lead));
                assert_eq!(g.gamble_outcomes(seat), Some([true; Rank::COUNT]));
                assert_eq!(g.gamble_outcomes(1 - seat), None);
                let legal = g.legal_actions();
                assert!(legal.contains(&bot::Action::Gamble));
                assert!(!legal.contains(&bot::Action::PickUp));
                assert!(hand.iter().enumerate().any(|(i, _)| g.can_play(i)));
                assert!(hand.iter().enumerate().all(|(i, card)| g.can_play(i) == (Some(card.rank) == g.forced_lead)));

                assert!(g.gamble());
                assert_eq!(g.last_card, Some(top));
                assert_eq!(g.forced_lead, None);
                assert_eq!(g.stock.len(), stock_last);
                assert_eq!(g.players[seat].hand, hand);
                assert!(g.history.iter().any(|e| matches!(e, PublicEvent::Revealed {
                    seat: played_by, from: RevealSource::Stock, card, accepted: true,
                } if *played_by == seat && *card == top)));
                let knowledge = g.card_knowledge(1 - seat).unwrap();
                assert!(knowledge.known_opponent_hand.is_empty());
                assert_eq!(knowledge.unknown_opponent_hand, hand.len());
                let hidden_odds = knowledge.odds(counting::Concealed::OpponentHand);
                assert_eq!(hidden_odds.len(), knowledge.unknown.len()); // no compulsory rank exclusions
                if rank == Rank::Ten {
                    assert!(g.pile.is_empty() && g.turn == seat);
                    assert_eq!(g.discarded_count(), 1);
                    // Forced opening rank is gone; the clear gives a fresh choice.
                    assert!(g.can_gamble());
                    assert_eq!(g.gamble_outcomes(seat), Some([true; Rank::COUNT]));
                } else {
                    assert_eq!(g.pile, [top]);
                    assert_eq!(g.turn, 1 - seat);
                }
            }
        }
    }

    #[test]
    fn house_open_stock_does_not_override_zones_or_stock_availability() {
        let mut opening = Game::new(0);
        assert!(opening.set_rules(RuleSet::House));
        opening.start();
        let seat = opening.turn;
        let mut g = opening.clone();
        g.stock.clear();
        assert!(!g.gamble() && !g.can_gamble() && g.gamble_outcomes(seat).is_none());
        let index = g.players[seat].hand.iter().position(|c| Some(c.rank) == g.forced_lead).unwrap();
        assert!(g.play(&[index]));
        assert_eq!(g.forced_lead, None);

        let mut g = opening.clone();
        g.players[seat].hand.clear();
        assert_eq!(g.zone(), Zone::Open);
        assert!(!g.gamble() && !g.can_gamble());
        g.players[seat].open.clear();
        assert_eq!(g.zone(), Zone::Hidden);
        assert!(!g.gamble() && !g.can_gamble());
        let mut g = opening;
        g.winner = Some(seat);
        assert!(!g.gamble() && !g.can_gamble());
    }

    #[test]
    fn forced_gamble_failure_and_refill() {
        let mut g = fixture();
        g.pile = vec![c(14, 0)];
        g.stock = vec![c(10, 0), c(4, 0)];
        g.players[0].hand = vec![c(3, 0)];
        assert!(!g.play(&[0]));
        assert!(g.gamble());
        assert_eq!(g.players[0].hand, vec![c(3, 0), c(14, 0), c(4, 0)]);
        assert_eq!(g.last_card, Some(c(4, 0)));
        assert_eq!(g.turn, 1);
        let mut g = fixture();
        g.pile = vec![c(14, 0)];
        g.stock = vec![c(5, 2), c(6, 2), c(10, 0)];
        g.players[0].hand = vec![c(3, 0), c(4, 0)];
        assert!(g.gamble());
        assert_eq!(g.turn, 0);
        assert!(g.pile.is_empty());
        assert_eq!(g.players[0].hand.len(), 3);
        assert_eq!(g.stock.len(), 1);
    }

    #[test]
    fn blind_is_unreadable_until_chosen_and_failure_returns_to_hand() {
        let mut g = fixture();
        g.pile = vec![c(9, 0)];
        g.players[0].hand = vec![c(11, 0)];
        g.players[0].open = vec![c(12, 0)];
        assert_eq!(g.zone(), Zone::Hand);
        assert!(g.play(&[0]));
        g.turn = 0;
        assert_eq!(g.zone(), Zone::Open);
        assert!(g.play(&[0]));
        g.turn = 0;
        assert_eq!(g.zone(), Zone::Hidden);
        assert!(g.can_play(0), "blind card value must not affect legal-reveal indicator");
        assert!(!g.pickup());
        assert!(g.play(&[0]));
        assert_eq!(g.last_card, Some(c(5, 0)));
        assert_eq!(g.players[0].hand.len(), 4);
        assert!(g.winner.is_none());
        assert_eq!(g.turn, 1);
    }

    #[test]
    fn opening_tie_and_stock_free_legal_last_special() {
        let mut g = Game::new(0);
        g.players[0].hand[0] = c(3, 0);
        g.players[1].hand[0] = c(3, 1);
        g.start();
        assert_eq!(g.turn, 0);
        assert_eq!(g.forced_lead, Some(Rank::Three));
        let mut g = fixture();
        g.pile = vec![c(13, 0)];
        g.players[0].hidden[0] = c(10, 0);
        assert!(g.play(&[0]));
        assert_eq!(g.winner, Some(0));
        assert!(g.pile.is_empty());
        assert!(!g.play(&[0]));
    }

    #[test]
    fn house_temporary_stacks_chain_then_return_before_opening_lead() {
        let mut g = Game::new(261);
        assert!(g.set_rules(RuleSet::House));
        let base = g.players[0].open.clone();
        let other = g.players[1].clone();
        let first = c(3, 2);
        let second = c(3, 0);
        let private = c(6, 1);
        let check_deck = |game: &Game| {
            let cards: Vec<_> =
                game.players.iter().flat_map(|p| p.open.iter().chain(&p.hidden).chain(&p.hand)).chain(&game.stock).copied().collect();
            assert_eq!(cards.len(), 52);
            assert_eq!(cards.into_iter().collect::<HashSet<_>>().len(), 52);
        };
        assert!(!g.stack_open(0, 0, 2));
        assert!(g.can_set_rules());
        assert_eq!(g.stock.len(), 34);
        assert!(g.stack_open(0, 0, 1));
        assert_eq!(g.players[0].hand, [c(5, 1), c(10, 1), second]);
        assert_eq!(g.stock.len(), 33);
        assert!(!g.set_rules(RuleSet::Standard));
        assert!(!g.swap_open(0, 1) && !g.swap_open(0, 2));
        assert!(!g.gamble() && g.legal_actions().is_empty());
        check_deck(&g);
        assert!(g.stack_open(2, 0, 2));
        assert_eq!(g.players[0].hand, [c(5, 1), c(10, 1), private]);
        assert_eq!(g.players[0].open, [base[0], base[1], first, second, base[2]]);
        assert_eq!(g.stock.len(), 32);
        assert!(g.card_knowledge(1).unwrap().known_opponent_hand.is_empty());
        check_deck(&g);
        g.start();
        g.start();
        assert_eq!(g.stock.len(), 32);
        assert_eq!(g.players[0].hand, [c(5, 1), c(10, 1), private, first, second]);
        assert_eq!(g.players[0].open, base);
        assert_eq!(g.players[1].hand, other.hand);
        assert_eq!(g.players[1].open, other.open);
        assert_eq!((g.turn, g.forced_lead), (0, Some(Rank::Three)));
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [second, first]);
        assert_eq!(g.card_knowledge(1).unwrap().unknown_opponent_hand, 3);
        assert!(!g.stack_open(3, 0, 1));
        check_deck(&g);
        assert!(g.play(&[3]));
        assert_eq!(g.observation().card_knowledge.known_opponent_hand, [second]);
    }

    #[test]
    fn house_distinguishes_matching_bases_and_never_tops_up_an_oversized_hand() {
        let mut g = Game::new(0);
        assert!(g.set_rules(RuleSet::House));
        g.players[0].open = vec![c(4, 0), c(4, 1), c(8, 1)];
        g.players[0].hand = vec![c(4, 2), c(4, 3), c(5, 1), c(9, 0), c(7, 0)];
        g.players[1].open[0] = c(5, 3);
        g.stock = vec![c(6, 3)];
        assert!(!g.stack_open(2, 1, 0));
        assert!(!g.stack_open(0, usize::MAX, 0));
        assert!(!g.stack_open(0, 0, usize::MAX));
        assert!(!g.stack_open(usize::MAX, 0, 0));
        assert!(g.stack_open(0, 0, 0));
        assert!(g.stack_open(0, 0, 2));
        assert!(g.swap_open(0, 4));
        assert!(!g.swap_open(0, 2));
        assert_eq!(g.stock, [c(6, 3)]);
        g.start();
        assert_eq!(g.players[0].open, [c(4, 0), c(4, 1), c(5, 1)]);
        assert_eq!(g.players[0].hand, [c(8, 1), c(9, 0), c(7, 0), c(4, 2), c(4, 3)]);
        assert_eq!(g.stock, [c(6, 3)]);
    }

    #[test]
    fn house_setup_can_relocate_suffixes_between_matching_piles() {
        let mut g = Game::new(38521);
        assert!(g.set_rules(RuleSet::House));
        let base = g.players[0].open.clone();
        let other_open = g.players[1].open.clone();
        let hidden = g.players[0].hidden.clone();
        let (first, second) = (c(5, 3), c(5, 2));
        let cards = |game: &Game| -> HashSet<Card> {
            game.players.iter().flat_map(|p| p.hand.iter().chain(&p.open).chain(&p.hidden)).chain(&game.stock).copied().collect()
        };
        let deck = cards(&g);
        assert_eq!(deck.len(), 52);
        assert!(g.stack_open(0, 0, 0));
        assert!(g.stack_open(2, 0, 1));
        assert_eq!(g.players[0].open, [base[0], first, second, base[1], base[2]]);
        let stock = g.stock.clone();
        let hand = g.players[0].hand.clone();
        let before = format!("{g:?}");
        for (from, to) in [(0, 4), (1, 0), (1, 2), (2, 3), (2, usize::MAX), (usize::MAX, 4)] {
            assert!(!g.can_move_setup_extra(from, to));
            assert!(!g.move_setup_extra(from, to));
        }
        for index in [0, 3, 4, usize::MAX] {
            assert!(!g.can_return_setup_extra(index));
            assert!(!g.return_setup_extra(index));
        }
        assert_eq!(format!("{g:?}"), before);
        assert!(g.can_move_setup_extra(2, 4));
        assert!(g.move_setup_extra(2, 4));
        assert_eq!(g.players[0].open, [base[0], first, base[1], base[2], second]);
        assert!(g.move_setup_extra(4, 0)); // target its base, append above the first extra
        assert_eq!(g.players[0].open, [base[0], first, second, base[1], base[2]]);
        assert_eq!(g.setup_pile_range(2), Some(0..3));
        assert_eq!(g.setup_extra_range(1), Some(1..3));
        assert_eq!(g.setup_extra_range(2), Some(2..3));
        assert!(g.move_setup_extra(1, 4)); // both extras, toward a later pile
        assert_eq!(g.players[0].open, [base[0], base[1], base[2], first, second]);
        assert!(g.move_setup_extra(3, 0)); // both extras, back to an earlier pile
        assert_eq!(g.players[0].open, [base[0], first, second, base[1], base[2]]);
        assert_eq!(g.stock, stock);
        assert_eq!(g.players[0].hand, hand);
        assert!(g.card_knowledge(1).unwrap().known_opponent_hand.is_empty());
        assert_eq!(g.players[1].open, other_open);
        assert_eq!(g.players[0].hidden, hidden);
        assert_eq!(cards(&g), deck);
        assert_eq!(g.players.iter().map(|p| p.open.len() + p.hand.len() + p.hidden.len()).sum::<usize>() + g.stock.len(), 52);
    }

    #[test]
    fn manual_house_return_is_public_and_can_be_restacked_without_draw() {
        let mut g = Game::new(38521);
        assert!(g.set_rules(RuleSet::House));
        let base = g.players[0].open.clone();
        assert!(g.stack_open(0, 0, 0));
        let stock = g.stock.clone();
        let (extra, private) = (c(5, 3), c(5, 2));
        assert!(g.return_setup_extra(1));
        assert_eq!(g.players[0].hand, [c(14, 3), c(10, 1), private, extra]);
        assert_eq!(g.players[0].open, base);
        assert_eq!(g.stock, stock);
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [extra]);
        assert_eq!(g.card_knowledge(1).unwrap().unknown_opponent_hand, 3);
        assert!(g.can_swap_open(0));
        assert!(!g.set_rules(RuleSet::Standard));
        assert!(g.stack_open(3, 0, 2));
        assert!(g.card_knowledge(1).unwrap().known_opponent_hand.is_empty());
        assert_eq!(g.stock, stock);
        g.start();
        assert_eq!(g.players[0].hand, [c(14, 3), c(10, 1), private, extra]);
        assert_eq!(g.players[0].open, base);
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [extra]);
        assert!(!g.return_setup_extra(1) && !g.move_setup_extra(1, 2));
    }

    #[test]
    fn house_relocation_and_return_do_not_require_stock_and_never_grant_a_draw() {
        let mut g = Game::new(38521);
        assert!(g.set_rules(RuleSet::House));
        g.stock.truncate(1);
        assert!(g.stack_open(0, 0, 0));
        assert!(g.stock.is_empty());
        assert!(g.move_setup_extra(1, 3));
        assert!(g.return_setup_extra(3));
        assert!(g.stock.is_empty());
        assert_eq!(g.players[0].hand.len(), 4);
        assert_eq!(g.players[0].open.len(), 3);
    }

    #[test]
    fn house_can_return_multiple_extras_but_never_the_base() {
        let mut g = Game::new(38521);
        assert!(g.set_rules(RuleSet::House));
        let base = g.players[0].open.clone();
        let private = c(6, 1);
        let (first, second) = (c(5, 3), c(5, 2));
        assert!(g.stack_open(0, 0, 0));
        assert!(g.stack_open(2, 0, 1));
        let stock = g.stock.clone();
        assert!(!g.return_setup_extra(0));
        assert!(g.return_setup_extra(1));
        assert_eq!(g.players[0].open, base);
        assert_eq!(g.players[0].hand, [c(14, 3), c(10, 1), private, first, second]);
        assert_eq!(g.stock, stock);
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [second, first]);
        assert_eq!(g.card_knowledge(1).unwrap().unknown_opponent_hand, 3);
        assert!(!g.can_set_rules());
        g.start();
        assert_eq!(g.players[0].hand, [c(14, 3), c(10, 1), private, first, second]);
    }

    #[test]
    fn house_different_rank_replaces_whole_pile_without_refilling() {
        let mut g = Game::new(38521);
        let base = g.players[0].open.clone();
        let before = format!("{g:?}");
        assert!(!g.replace_setup_pile(1, 0));
        assert_eq!(format!("{g:?}"), before);
        assert!(g.set_rules(RuleSet::House));
        // Reveal a card into hand, then confirm replacement forgets it again.
        assert!(g.swap_open(1, 1));
        let incoming = base[1];
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [incoming]);
        let (first, second, private) = (c(5, 3), c(5, 2), c(6, 1));
        assert!(g.stack_open(0, 0, 0));
        assert!(g.stack_open(2, 0, 1));
        let stock = g.stock.clone();
        let deck = |g: &Game| -> Vec<_> {
            let mut cards: Vec<_> =
                g.players.iter().flat_map(|p| p.hand.iter().chain(&p.open).chain(&p.hidden)).chain(&g.stock).copied().collect();
            cards.sort_unstable_by_key(|c| (c.rank, c.suit));
            cards
        };
        let before_deck = deck(&g);
        let before = format!("{g:?}");
        for (hand, open) in [(usize::MAX, 1), (0, usize::MAX)] {
            assert!(!g.can_replace_setup_pile(hand, open));
            assert!(!g.replace_setup_pile(hand, open));
        }
        assert_eq!(format!("{g:?}"), before);
        assert!(g.can_replace_setup_pile(0, 1));
        assert!(g.replace_setup_pile(0, 1));
        assert_eq!(g.players[0].open, [incoming, c(14, 3), base[2]]);
        assert_eq!(g.players[0].hand, [c(10, 1), private, base[0], first, second]);
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [base[0], second, first]);
        assert_eq!(g.card_knowledge(1).unwrap().unknown_opponent_hand, 2);
        assert!(!g.replace_setup_pile(2, 2)); // equal rank belongs to stack
        assert!(g.setup_extras.is_empty());
        assert_eq!(g.stock, stock);
        assert_eq!(before_deck.len(), 52);
        assert_eq!(deck(&g), before_deck);
        g.start();
        assert!(!g.can_replace_setup_pile(0, 0));
        assert!(!g.replace_setup_pile(0, 0));
        assert_eq!(deck(&g), before_deck);
    }

    #[test]
    fn house_base_merge_is_atomic_keeps_all_piles_and_refills_the_hand() {
        for size in DealSize::ALL {
            let n = size.get();
            let mut g = (0..4096)
                .map(|seed| Game::with_rules(seed, RuleSet::House, size))
                .find(|deal| {
                    n == 1
                        || deal.players[0]
                            .open
                            .iter()
                            .enumerate()
                            .any(|(i, card)| deal.players[0].open[..i].iter().any(|c| c.rank == card.rank))
                })
                .unwrap();
            let before = format!("{g:?}");
            assert!(!g.merge_setup_base(0, 0, 0));
            assert!(!g.merge_setup_base(0, usize::MAX, 0));
            assert_eq!(format!("{g:?}"), before);
            if n == 1 {
                assert!(!g.can_merge_setup_base(0, 0)); // only one pile
                assert_eq!(g.players[0].hand.len(), 1);
                continue;
            }
            let stock = g.stock.clone();
            let pair = g.players[0]
                .open
                .iter()
                .enumerate()
                .find_map(|(i, card)| g.players[0].open[..i].iter().position(|c| c.rank == card.rank).map(|j| (j, i)))
                .unwrap();
            for (from, to) in [pair, (pair.1, pair.0)] {
                let mut g = g.clone();
                let incoming = g.players[0].hand[0];
                let outgoing = g.players[0].open[from];
                let target = g.players[0].open[to];
                let before = format!("{g:?}");
                assert!(g.can_merge_setup_base(from, to));
                assert!(!g.merge_setup_base(from, to, usize::MAX));
                assert_eq!(format!("{g:?}"), before);
                assert!(g.merge_setup_base(from, to, 0));
                assert_eq!(g.stock, stock[..stock.len() - 1]);
                assert_eq!(g.players[0].hand.len(), n);
                assert_eq!(g.players[0].hand.last(), stock.last());
                assert_eq!(g.players[0].open.len(), n + 1);
                assert!(g.card_knowledge(1).unwrap().known_opponent_hand.is_empty());
                let target_slot = g.players[0].open.iter().position(|&c| c == target).unwrap();
                assert_eq!(g.players[0].open[target_slot + 1], outgoing);
                assert!(g.is_setup_extra(target_slot + 1));
                assert!(!g.can_set_rules());
                assert_complete_deck(&g);
                g.start();
                assert_eq!(g.players[0].open.len(), n);
                assert!(g.players[0].open.contains(&incoming) && g.players[0].open.contains(&target));
                assert_eq!(g.players[0].hand.len(), n + 1);
                assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, [outgoing]);
                assert!(!g.merge_setup_base(from, to, 0));
                assert_complete_deck(&g);
            }
        }
        let mut standard = Game::new(4592);
        assert_eq!(standard.players[0].open[0].rank, standard.players[0].open[1].rank);
        assert!(!standard.merge_setup_base(0, 1, 0));
    }

    #[test]
    fn house_base_merge_does_not_draw_if_no_refill_is_possible_or_needed() {
        for empty_stock in [false, true] {
            let mut g = Game::with_rules(4592, RuleSet::House, DealSize::STANDARD);
            let extra = if empty_stock {
                g.players[1].hand.append(&mut g.stock);
                0
            } else {
                g.players[0].hand.push(g.stock.pop().unwrap());
                1
            };
            let stock = g.stock.clone();
            assert!(g.merge_setup_base(0, 1, 0));
            assert_eq!(g.stock, stock);
            assert_eq!(g.players[0].hand.len(), g.deal_size().get() + extra - 1);
            assert_complete_deck(&g);
        }
    }

    #[test]
    fn house_replacement_needs_neither_stock_nor_a_second_hand_card() {
        let mut g = Game::new(38521);
        assert!(g.set_rules(RuleSet::House));
        let base = g.players[0].open[0];
        let ace = g.players[0].hand[1];
        g.stock.clear();
        g.players[0].hand = vec![ace];
        assert!(g.replace_setup_pile(0, 0));
        assert_eq!(g.players[0].open[0], ace);
        assert_eq!(g.players[0].hand, [base]);
        assert!(g.stock.is_empty());
        // A singleton replacement is equivalent to an ordinary swap and
        // does not irreversibly lock the preset by itself.
        assert!(g.can_set_rules());
    }

    #[test]
    fn setup_stack_on_opponent_refills_and_survives_start() {
        let mut g = Game::new(1);
        g.players[0].hand = vec![c(3, 0), c(5, 0), c(7, 0)];
        g.players[1].open = vec![c(3, 1), c(9, 0), c(13, 0)];
        assert!(!g.stack_open(1, 1, 0));
        assert!(g.stack_open(0, 1, 0));
        assert_eq!(g.players[0].hand.len(), 3);
        assert_eq!(g.stock.len(), 33);
        assert_eq!(&g.players[1].open[..2], &[c(3, 1), c(3, 0)]);
        assert!(!g.swap_open(0, 0));
        assert!(!g.set_rules(RuleSet::House));
        assert!(!g.return_setup_extra(1) && !g.move_setup_extra(1, 0));
        g.start();
        assert_eq!(&g.players[1].open[..2], &[c(3, 1), c(3, 0)]);
    }
}

#[cfg(test)]
mod stock_relead_tests {
    use super::*;
    use crate::bot::{Action, Phase, RevealSource, VisibleZone};

    fn card(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    fn dealt(rules: RuleSet, hands: [Vec<Card>; 2], pile: Vec<Card>, stock: Vec<Card>) -> Game {
        let mut game = Game::with_rules(1, rules, DealSize::STANDARD);
        game.setup = false;
        game.players = hands.map(|hand| Player { hand, ..Player::default() });
        game.stock = stock;
        game.pile = pile;
        game
    }

    #[test]
    fn house_can_follow_a_clear_with_hand_or_blind_stock_even_when_hand_is_legal() {
        let mut game = dealt(
            RuleSet::House,
            [vec![card(10, 0), card(3, 0), card(4, 0), card(5, 0)], vec![card(13, 0)]],
            vec![card(9, 0)],
            vec![card(6, 0), card(7, 0)],
        );
        assert!(game.play(&[0]));
        assert_eq!(game.turn, 0);
        assert!(game.pile.is_empty());
        assert_eq!(game.gamble_outcomes(0), Some([true; Rank::COUNT]));
        assert_eq!(game.gamble_outcomes(1), None);

        let from_hand = Action::Play { from: VisibleZone::Hand, slots: vec![0] };
        let menu = game.observation();
        assert_eq!(menu.phase, Phase::Play(Zone::Hand));
        assert!(menu.legal_actions.contains(&from_hand) && menu.legal_actions.contains(&Action::Gamble));
        assert_eq!(menu.pile, []);
        assert!(!game.pickup());

        let mut with_hand = game.clone();
        assert!(with_hand.apply_action(&from_hand));
        assert_eq!(with_hand.pile, [card(3, 0)]);
        assert_eq!(with_hand.turn, 1);
        assert!(!with_hand.stock_relead);

        let hand_before = game.players[0].hand.clone();
        assert!(game.apply_action(&Action::Gamble));
        assert_eq!(game.pile, [card(7, 0)]);
        assert_eq!(game.stock, [card(6, 0)]);
        assert_eq!(game.players[0].hand, hand_before);
        assert_eq!(game.turn, 1);
        assert!(!game.stock_relead);
        assert!(matches!(game.history.back(), Some(PublicEvent::Revealed { from: RevealSource::Stock, accepted: true, .. })));

        // When the opponent picks up, both lead choices are available again.
        assert!(game.pickup());
        assert_eq!(game.turn, 0);
        assert!(game.pile.is_empty() && game.can_play(0));
        assert!(game.legal_actions().contains(&Action::Gamble));
        assert_eq!(game.gamble_outcomes(0), Some([true; Rank::COUNT]));
        assert!(game.gamble());
        assert_eq!(game.pile, [card(6, 0)]);
        assert!(game.stock.is_empty());
        assert_eq!(game.players[0].hand, hand_before);
        assert_eq!(game.turn, 1);
    }

    #[test]
    fn pickup_gives_the_stock_option_only_with_house_rules_and_stock_remaining() {
        for (rules, stock) in [(RuleSet::Standard, vec![card(6, 0)]), (RuleSet::House, vec![])] {
            let mut game = dealt(rules, [vec![card(3, 0)], vec![card(4, 0)]], vec![card(9, 0)], stock);
            assert!(game.pickup());
            assert_eq!(game.turn, 1);
            assert!(game.pile.is_empty() && game.can_play(0));
            assert!(!game.stock_relead && !game.can_gamble() && !game.gamble());
            assert!(!game.legal_actions().contains(&Action::Gamble));
        }
    }

    #[test]
    fn four_of_a_kind_and_consecutive_stock_tens_renew_relead_until_empty() {
        let mut game = dealt(
            RuleSet::House,
            [vec![card(7, 3), card(3, 0), card(4, 0), card(5, 0)], vec![card(13, 0)]],
            vec![card(7, 0), card(7, 1), card(7, 2)],
            vec![card(10, 1), card(10, 0)],
        );
        assert!(game.play(&[0]));
        assert!(game.stock_relead && game.can_gamble());
        assert_eq!(game.discarded_count(), 4);
        for cleared in [5, 6] {
            assert!(game.gamble());
            assert_eq!(game.discarded_count(), cleared);
            assert!(game.pile.is_empty());
            assert_eq!(game.turn, 0);
        }
        assert!(game.stock.is_empty() && game.can_play(0));
        assert!(!game.stock_relead && !game.can_gamble() && !game.gamble());
    }

    #[test]
    fn standard_has_no_stock_relead_after_clear_even_with_stock_left() {
        for (pile, first) in [(vec![card(9, 0)], card(10, 0)), (vec![card(7, 0), card(7, 1), card(7, 2)], card(7, 3))] {
            let mut game =
                dealt(RuleSet::Standard, [vec![first, card(3, 0), card(4, 0), card(5, 0)], vec![card(13, 0)]], pile, vec![card(6, 0)]);
            assert!(game.play(&[0]));
            assert_eq!(game.turn, 0);
            assert!(game.pile.is_empty() && !game.stock.is_empty() && game.can_play(0));
            assert!(!game.stock_relead && !game.can_gamble() && !game.gamble());
            assert!(!game.legal_actions().contains(&Action::Gamble));
        }
    }

    #[test]
    fn clear_that_refills_from_last_stock_card_has_no_relead_privilege() {
        let mut game =
            dealt(RuleSet::House, [vec![card(10, 0), card(3, 0), card(4, 0)], vec![card(13, 0)]], vec![card(9, 0)], vec![card(6, 0)]);
        assert!(game.play(&[0]));
        assert_eq!(game.turn, 0);
        assert_eq!(game.players[0].hand, [card(3, 0), card(4, 0), card(6, 0)]);
        assert!(game.stock.is_empty() && game.can_play(0));
        assert!(!game.stock_relead && !game.can_gamble());
        assert!(!game.is_finished());
    }
}

#[cfg(feature = "observer-tables")]
pub mod observation_table5;

#[cfg(feature = "observer-tables")]
pub mod observation_open;

#[cfg(not(feature = "observer-tables"))]
#[allow(dead_code)]
mod observation_open;

const STANDARD_TABLE: bool = false;

#[allow(dead_code)]
pub mod standard_open;

#[cfg(target_arch = "wasm32")]
mod web_clock;
