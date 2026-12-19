//! Archived Guard starter for the House-only ladder. Policies use seat-scoped observations.
use super::{Action, Bot, HeuristicBot, Observation, Phase, VisibleZone};
use std::collections::VecDeque;
pub mod pressure;
pub mod reserve;
pub mod tempo;
use crate::{counting::Concealed, Card, Rank, RuleSet, Zone};

/// Progressively enables the additions so they can be benchmarked separately.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HouseProfile {
    Runs,
    Tactical,
    TacticalWithDefense,
    Endgame,
    Full,
}

/// The desktop does not select this policy. For Standard or blind-only play
/// it delegates exactly to the original heuristic with the same seed.
#[derive(Clone, Debug)]
pub struct HousePolicy {
    fallback: HeuristicBot,
    profile: HouseProfile,
}

impl HousePolicy {
    pub fn new(seed: u64, profile: HouseProfile) -> Self {
        Self { fallback: HeuristicBot::new(seed), profile }
    }
}

fn ordinary(rank: u8) -> bool {
    Rank::try_from(rank).is_ok_and(|r| RuleSet::House.can_finish_with(r))
}
fn accepts(top: u8, rank: u8) -> bool {
    rank == 2 || rank == 10 || top == 2 || rank >= top
}
fn reserve(rank: u8) -> f64 {
    match rank {
        2 => 10.,
        10 => 23.,
        14 => 9.,
        r => f64::from(r.saturating_sub(6)) * 1.65,
    }
}

struct View<'a> {
    given: &'a Observation,
    own: &'a [Card],
    last_zone: bool,
    opp_count: usize,
    block: [f64; 15],
    top: u8,
}

impl<'a> View<'a> {
    fn new(given: &'a Observation) -> Self {
        let own = &given.players[given.seat];
        let opp = &given.players[1 - given.seat];
        let last_zone = given.stock_count == 0 && own.hidden_count == 0 && (given.own_hand.is_empty() || own.open.is_empty());
        let exact = if opp.hand_count > 0 { &given.card_knowledge.known_opponent_hand } else { &opp.open };
        let unknown_slots = if opp.hand_count > 0 {
            given.card_knowledge.unknown_opponent_hand
        } else {
            usize::from(opp.open.is_empty() && opp.hidden_count > 0)
        };
        let active = if opp.hand_count > 0 {
            opp.hand_count
        } else if !opp.open.is_empty() {
            opp.open.len()
        } else {
            opp.hidden_count
        };
        let opp_total = opp.hand_count + opp.open.len() + opp.hidden_count;
        // Uniform allocation of *publicly unseen* cards. For House we
        // never infer that a pickup/gamble excludes any ranks.
        let mut block = [0.; 15];
        for top in 2u8..=14 {
            let can_respond = |r| accepts(top, r) && (opp_total > 1 || given.stock_count > 0 || ordinary(r));
            if active == 0 || exact.iter().any(|c| can_respond(u8::from(c.rank))) {
                continue;
            }
            let unseen = &given.card_knowledge.unknown;
            let good = unseen.iter().filter(|c| can_respond(u8::from(c.rank))).count();
            let bad = unseen.len() - good;
            let unknown = unknown_slots.min(unseen.len());
            // Probability no such card: sample without replacement.
            block[usize::from(top)] = (0..unknown).fold(1., |p, i| p * bad.saturating_sub(i) as f64 / (unseen.len() - i) as f64);
        }
        Self {
            given,
            own: if given.own_hand.is_empty() { &own.open } else { &given.own_hand },
            last_zone,
            opp_count: opp_total,
            block,
            top: given.pile.last().map_or(2, |c| u8::from(c.rank)),
        }
    }

    fn pos_from(&self, from: VisibleZone) -> &[Card] {
        match from {
            VisibleZone::Hand => &self.given.own_hand,
            VisibleZone::Open => &self.given.players[self.given.seat].open,
        }
    }

    fn pressure(&self, top: u8, pile_count: usize) -> f64 {
        // Opponent unable to play now may still get a legal stock gamble.
        let w = if self.given.stock_count == 0 && self.opp_count <= 3 { 53. } else { 23. };
        self.block[usize::from(top)] * (w + pile_count.min(9) as f64 * 2.)
    }

    fn retained_turn(&self, high: u8, tail: usize) -> bool {
        high == 10 || 4 <= tail + self.given.pile.iter().rev().take_while(|c| u8::from(c.rank) == high).take(4).count()
    }

    fn move_stats(&self, from: VisibleZone, slots: &[usize]) -> (u8, u8, bool, f64) {
        let cards = self.pos_from(from);
        let low = slots.iter().map(|&i| u8::from(cards[i].rank)).min().expect("nonempty menu play");
        let high = slots.iter().map(|&i| u8::from(cards[i].rank)).max().expect("nonempty menu play");
        // A straight starts with a different rank than its top, so it
        // cannot continue a same-rank streak already on the pile.
        let clear = low == high && self.retained_turn(high, slots.len());
        let cost: f64 = slots.iter().map(|&i| reserve(u8::from(cards[i].rank))).sum();
        (low, high, clear, cost)
    }

    fn result(&self, from: VisibleZone, slots: &[usize]) -> u8 {
        if !self.last_zone {
            return 0;
        }
        let cards = self.pos_from(from);
        if slots.len() == cards.len() {
            return 3;
        }
        let (_, high, clear, _) = self.move_stats(from, slots);
        if !can_finish_in_one(cards.iter().enumerate().filter_map(|(i, c)| (!slots.contains(&i)).then_some(u8::from(c.rank)))) {
            return 0;
        }
        // A clear retains the turn. Otherwise a 100% public exclusion
        // means the other player cannot make a legal reply; their pickup
        // (or unsuccessful blind reveal) gives us an empty pile.
        if clear {
            2
        } else if self.block[usize::from(high)] == 1. {
            1
        } else {
            0
        }
    }

    fn avoid_immediate_loss(&self, from: VisibleZone, slots: &[usize]) -> bool {
        if self.given.stock_count != 0 || self.opp_count != 1 {
            return false;
        }
        let (_, high, clear, _) = self.move_stats(from, slots);
        if self.last_zone && !self.pos_from(from).iter().enumerate().any(|(i, c)| !slots.contains(&i) && ordinary(u8::from(c.rank))) {
            return false;
        }
        clear || self.block[usize::from(high)] == 1.
    }

    fn run_upgrade(&self, from: VisibleZone, slots: &[usize], old: &[usize]) -> Option<(usize, u8)> {
        if self.given.stock_count > 4 || self.last_zone || slots.len() < old.len() + 2 {
            return None;
        }
        let (low, high, _, _) = self.move_stats(from, slots);
        let (old_low, _, old_clear, _) = self.move_stats(from, old);
        // Keep the baseline approach of draining low ranks before
        // exhausting high cards/wilds. Only extend a short ordinary
        // play into a materially longer low-rank run, or use a two-led
        // run if it sheds blocked cards rather than a high singleton.
        let eligible = (low >= 3 && low <= old_low && high <= 9) || (low == 2 && old_low >= 11 && high <= 8 && self.given.stock_count == 0);
        (!old_clear && low != high && eligible).then_some((slots.len(), 14 - high))
    }

    fn gamble(&self, elective: bool) -> f64 {
        let count = self.given.pile.len();
        let odds = self.given.card_knowledge.odds(Concealed::Stock);
        if odds.is_empty() {
            return if elective { f64::NEG_INFINITY } else { 0. };
        }
        let hit: f64 = odds.iter().filter(|p| accepts(self.top, u8::from(p.card.rank))).map(|p| p.probability).sum();
        if elective && (hit < 0.70 || count > 4 || self.opp_count <= 3) {
            return f64::NEG_INFINITY;
        }
        let mut value = 0.;
        for odd in odds {
            let r = u8::from(odd.card.rank);
            let reward = if !accepts(self.top, r) {
                -20. - (count.min(12) * 5) as f64
            } else if self.retained_turn(r, 1) {
                13. + (count.min(10) * 3) as f64
            } else {
                5. + self.pressure(r, count + 1)
            };
            value += reward * odd.probability;
        }
        if !self.own.iter().any(|c| ordinary(u8::from(c.rank))) && count <= 3 {
            value += 6.;
        }
        value
    }

    fn pickup(&self, elective: bool) -> f64 {
        let pile = &self.given.pile;
        let has_finisher = self.own.iter().any(|c| ordinary(u8::from(c.rank)));
        if elective {
            // Deliberately gain an ordinary finisher only if we've no such
            // card left, no further reserve cards, and no stock to draw.
            if !self.last_zone || has_finisher || self.opp_count < 3 || pile.len() > 3 || !pile.iter().any(|c| ordinary(u8::from(c.rank))) {
                return f64::NEG_INFINITY;
            }
            return 55. - 4. * pile.len() as f64;
        }
        // Both failure paths give the turn away, but a failed gamble takes
        // one extra card. Direct pickup rarely beats a plausible gamble.
        -20. - (pile.len().min(12) * 5) as f64
    }
}

fn can_finish_in_one(ranks: impl Iterator<Item = u8>) -> bool {
    let mut mask = 0_u16;
    let mut count = 0_u32;
    for rank in ranks {
        mask |= 1_u16 << rank;
        count += 1;
    }
    if count == 0 || count > 8 {
        return false;
    }
    let low = mask.trailing_zeros();
    let high = 15 - mask.leading_zeros();
    if !ordinary(high as u8) {
        return false;
    }
    (low == high && count <= 4) || (count >= 3 && count == high - low + 1 && count == mask.count_ones() && mask & (1 << 10) == 0)
}

impl Bot for HousePolicy {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if view.rules != RuleSet::House || !matches!(view.phase, Phase::Play(Zone::Hand | Zone::Open)) {
            return self.fallback.choose(view);
        }
        let baseline = self.fallback.choose(view)?;
        let p = View::new(view);
        let tactical = self.profile != HouseProfile::Runs;
        let allow_runs = matches!(self.profile, HouseProfile::Runs | HouseProfile::Endgame | HouseProfile::Full);
        let mut best = baseline.clone();
        let mut winner = 0;
        let mut run = None;
        let mut defense = None;
        if let Action::Play { from, slots } = &baseline {
            let from = *from;
            if tactical {
                winner = p.result(from, slots);
            }
            let consider_defense = self.profile == HouseProfile::TacticalWithDefense && !p.avoid_immediate_loss(from, slots);
            for action in &view.legal_actions {
                let Action::Play { from: other, slots: next } = action else {
                    continue;
                };
                if *other != from {
                    continue;
                }
                let candidate = if tactical { p.result(from, next) } else { 0 };
                if candidate > winner {
                    best = action.clone();
                    winner = candidate;
                }
                if winner == 0 && consider_defense && p.avoid_immediate_loss(from, next) {
                    let (low, _, _, cost) = p.move_stats(from, next);
                    let key = (
                        std::cmp::Reverse(crate::reserve_value(Rank::try_from(low).expect("valid rank"))),
                        next.len(),
                        std::cmp::Reverse((100. * cost) as u16),
                    );
                    if defense.is_none_or(|old| key > old) {
                        defense = Some(key);
                        best = action.clone();
                    }
                }
                if winner == 0 && allow_runs {
                    if let Some(key) = p.run_upgrade(from, next, slots) {
                        if run.is_none_or(|old| key > old) {
                            run = Some(key);
                            best = action.clone();
                        }
                    }
                }
            }
            if self.profile == HouseProfile::Full && winner == 0 && run.is_none() {
                if view.legal_actions.contains(&Action::PickUp) && p.pickup(true).is_finite() {
                    best = Action::PickUp;
                } else if view.legal_actions.contains(&Action::Gamble) {
                    let (low, high, clear, cost) = p.move_stats(from, slots);
                    // Gamble only instead of surrendering a valuable
                    // singleton; a run/ordinary shedding or a clear on a
                    // meaningful pile is preferred.
                    if slots.len() == 1
                        && (cost >= 9. || (clear && view.pile.len() == 1))
                        && p.gamble(true) > 17. - cost + p.pressure(high, view.pile.len() + 1)
                        && low != 2
                    {
                        best = Action::Gamble;
                    }
                }
            }
        } else if self.profile == HouseProfile::Full
            && baseline == Action::Gamble
            && view.legal_actions.contains(&Action::PickUp)
            && p.pickup(false) > p.gamble(false)
        {
            best = Action::PickUp;
        }
        Some(best)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HouseV2Profile {
    Cycle,
    Guard,
    Regroup,
    Adaptive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Choice {
    Play(u8, u8, usize),
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Position {
    hand: [u8; 15],
    open: [u8; 15],
    rival_open: [u8; 15],
    rival_known: [u8; 15],
    rival_hand: usize,
    hidden: [usize; 2],
    pile_ranks: Vec<u8>,
    cleared: usize,
}

fn histogram(cards: &[Card]) -> [u8; 15] {
    let mut ranks = [0; 15];
    for c in cards {
        ranks[usize::from(u8::from(c.rank))] += 1;
    }
    ranks
}

impl Position {
    fn new(v: &Observation) -> Self {
        let own = &v.players[v.seat];
        let rival = &v.players[1 - v.seat];
        Self {
            hand: histogram(&v.own_hand),
            open: histogram(&own.open),
            rival_open: histogram(&rival.open),
            rival_known: histogram(&v.card_knowledge.known_opponent_hand),
            rival_hand: rival.hand_count,
            hidden: [own.hidden_count, rival.hidden_count],
            pile_ranks: v.pile.iter().map(|c| u8::from(c.rank)).collect(),
            cleared: v.discarded_count,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HouseV2 {
    original: HousePolicy,
    profile: HouseV2Profile,
    // One instance per seat and per deal. Positions contain no private
    // opponent information; equivalent suits do not mask a repeated play.
    recent: VecDeque<(Position, Choice)>,
    pub cycle_changes: usize,
    pub defense_changes: usize,
    pub regroup_changes: usize,
}

impl HouseV2 {
    pub fn new(seed: u64, profile: HouseV2Profile) -> Self {
        Self {
            original: HousePolicy::new(seed, HouseProfile::Full),
            profile,
            recent: VecDeque::new(),
            cycle_changes: 0,
            defense_changes: 0,
            regroup_changes: 0,
        }
    }
}

fn action_shape(p: &View<'_>, a: &Action) -> Choice {
    if let Action::Play { from, slots } = a {
        let (low, high, _, _) = p.move_stats(*from, slots);
        Choice::Play(low, high, slots.len())
    } else {
        Choice::Other
    }
}

fn keep_finisher(p: &View<'_>, from: VisibleZone, slots: &[usize]) -> bool {
    if !p.last_zone {
        return true;
    }
    let cards = p.pos_from(from);
    slots.len() == cards.len()
        || !cards.iter().any(|c| ordinary(u8::from(c.rank)))
        || cards.iter().enumerate().any(|(i, c)| !slots.contains(&i) && ordinary(u8::from(c.rank)))
}

fn known_win(p: &View<'_>, a: &Action) -> u8 {
    let Action::Play { from, slots } = a else {
        return 0;
    };
    let value = p.result(*from, slots);
    if value > 0 {
        return value;
    }
    let own = &p.given.players[p.given.seat];
    if *from == VisibleZone::Hand
        && p.given.stock_count == 0
        && own.hidden_count == 0
        && slots.len() == p.given.own_hand.len()
        && p.move_stats(*from, slots).2
        && can_finish_in_one(own.open.iter().map(|c| u8::from(c.rank)))
    {
        return 2;
    }
    0
}

impl Bot for HouseV2 {
    fn choose(&mut self, v: &Observation) -> Option<Action> {
        let original = self.original.choose(v)?;
        if v.rules != RuleSet::House || v.stock_count != 0 || !matches!(v.phase, Phase::Play(Zone::Hand | Zone::Open)) {
            return Some(original);
        }
        let p = View::new(v);
        let winning = v.legal_actions.iter().map(|a| (a, known_win(&p, a))).max_by_key(|(_, q)| *q);
        if let Some((a, q)) = winning {
            let original_quality = known_win(&p, &original);
            if q > original_quality {
                return Some(a.clone());
            }
            if q > 0 {
                return Some(original);
            }
        }
        let old_shape = action_shape(&p, &original);
        let pos = Position::new(v);
        let visited = |sign| self.recent.iter().filter(|(k, s)| *s == sign && k == &pos).count();
        let occurrences = self.recent.iter().filter(|(k, _)| k == &pos).count();
        let looping = occurrences >= 2 && visited(old_shape) > 0;
        let mut action = original.clone();
        let mut best = i64::MIN;
        // A legal alternate can drain a repeated pickup loop. Before reusing
        // a move, try other rank-equivalent choices at this same position.
        if looping {
            for a in &v.legal_actions {
                let Action::Play { from, slots } = a else {
                    continue;
                };
                if !keep_finisher(&p, *from, slots) || visited(action_shape(&p, a)) > 0 {
                    continue;
                }
                let (low, high, clear, cost) = p.move_stats(*from, slots);
                let safe = clear || (p.opp_count == 1 && p.block[usize::from(high)] == 1.);
                let score = i64::from(safe) * 90 + slots.len() as i64 * 24 - cost as i64 - i64::from(low);
                if score > best {
                    best = score;
                    action = a.clone();
                }
            }
            if action != original {
                self.cycle_changes += 1;
            }
        }
        let defense = matches!(self.profile, HouseV2Profile::Guard | HouseV2Profile::Adaptive);
        if action == original && defense && p.opp_count == 1 {
            let mut candidates = v.legal_actions.iter().filter(|a| {
                matches!(a,
                Action::Play { from, slots } if p.avoid_immediate_loss(*from, slots))
            });
            let safe_old = matches!(&original, Action::Play { from, slots } if p.avoid_immediate_loss(*from, slots));
            if !safe_old {
                let preferred = candidates
                    .find(|a| {
                        matches!(a, Action::Play { from, slots }
                    if p.move_stats(*from, slots).2)
                    })
                    .or_else(|| {
                        v.legal_actions.iter().find(|a| {
                            matches!(a,
                        Action::Play { from, slots } if p.avoid_immediate_loss(*from, slots))
                        })
                    });
                if let Some(a) = preferred.filter(|a| !looping || visited(action_shape(&p, a)) == 0) {
                    action = a.clone();
                    self.defense_changes += 1;
                }
            }
        }
        let regroup = matches!(self.profile, HouseV2Profile::Regroup | HouseV2Profile::Adaptive);
        if action == original && regroup && p.opp_count > 1 {
            if let Action::Play { from, slots } = &original {
                let (base_low, _, base_clear, _) = p.move_stats(*from, slots);
                if !base_clear && p.own.len() >= 5 {
                    for a in &v.legal_actions {
                        let Action::Play { from, slots: run } = a else {
                            continue;
                        };
                        if run.len() < slots.len() + 2 || !keep_finisher(&p, *from, run) || (looping && visited(action_shape(&p, a)) > 0) {
                            continue;
                        }
                        let (low, high, _, _) = p.move_stats(*from, run);
                        if low != high && low >= 3 && high <= 9 && low <= base_low + 3 {
                            let score = 20 * run.len() as i64 - i64::from(high);
                            if score > best {
                                best = score;
                                action = a.clone();
                            }
                        }
                    }
                    if action != original {
                        self.regroup_changes += 1;
                    }
                }
            }
        }
        if self.recent.len() >= 48 {
            self.recent.pop_front();
        }
        self.recent.push_back((pos, action_shape(&p, &action)));
        Some(action)
    }
}

#[derive(Clone, Debug)]
pub struct SearchGuard {
    guard: HouseV2,
    pub search_changes: usize,
    pub search_watchdogs: usize,
}
impl SearchGuard {
    pub fn new(seed: u64) -> Self {
        Self { guard: HouseV2::new(seed, HouseV2Profile::Guard), search_changes: 0, search_watchdogs: 0 }
    }
}

impl Bot for SearchGuard {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        let baseline = self.guard.choose(view)?;
        if view.rules != RuleSet::House || view.stock_count != 0 || view.phase != Phase::Play(Zone::Hand) {
            return Some(baseline);
        }
        let (action, watchdog) = super::ladder_endgame::endgame_measured(view, &baseline);
        self.search_watchdogs += usize::from(watchdog);
        let Some(action) = action else {
            return Some(baseline);
        };
        let p = View::new(view);
        if known_win(&p, &baseline) > 0 {
            return Some(baseline);
        }
        let key = Position::new(view);
        if let Some((pos, sign)) = self.guard.recent.back_mut() {
            if *pos == key {
                *sign = action_shape(&p, &action);
            }
        }
        self.search_changes += 1;
        Some(action)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StockVersion {
    EarlyTens,
    SearchTens,
    SearchAces,
    SearchHigh,
}

#[derive(Clone, Debug)]
pub struct StockGuard {
    guard: HouseV2,
    search: Option<SearchGuard>,
    version: StockVersion,
    pub stock_changes: usize,
}

impl StockGuard {
    pub fn new(seed: u64, version: StockVersion) -> Self {
        Self {
            guard: HouseV2::new(seed, HouseV2Profile::Guard),
            search: (version != StockVersion::EarlyTens).then(|| SearchGuard::new(seed)),
            version,
            stock_changes: 0,
        }
    }

    pub fn search_watchdogs(&self) -> usize {
        self.search.as_ref().map_or(0, |p| p.search_watchdogs)
    }

    pub fn search_changes(&self) -> usize {
        self.search.as_ref().map_or(0, |p| p.search_changes)
    }
}

impl Bot for StockGuard {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        let baseline = if let Some(search) = &mut self.search { search.choose(view)? } else { self.guard.choose(view)? };
        // Stock policies are disjoint from the search and cycle memory,
        // which activate only after stock is gone.
        let alternate = match self.version {
            StockVersion::EarlyTens | StockVersion::SearchTens => pressure::preserve_tens(view, &baseline),
            StockVersion::SearchAces => pressure::preserve_aces(view, &baseline),
            StockVersion::SearchHigh => pressure::preserve_high(view, &baseline),
        };
        if let Some(action) = alternate.filter(|a| a != &baseline && view.legal_actions.contains(a)) {
            self.stock_changes += 1;
            Some(action)
        } else {
            Some(baseline)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShapeVersion {
    Crown,
    Split,
    Both,
}

#[derive(Clone, Debug)]
pub struct ShapeGuard {
    stock: StockGuard,
    version: ShapeVersion,
    pub shape_changes: usize,
}

impl ShapeGuard {
    pub fn new(seed: u64, version: ShapeVersion) -> Self {
        Self { stock: StockGuard::new(seed, StockVersion::SearchTens), version, shape_changes: 0 }
    }
    pub fn search_watchdogs(&self) -> usize {
        self.stock.search_watchdogs()
    }
    pub fn search_changes(&self) -> usize {
        self.stock.search_changes()
    }
    pub fn stock_changes(&self) -> usize {
        self.stock.stock_changes
    }
}

impl Bot for ShapeGuard {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        let baseline = self.stock.choose(view)?;
        // These wrappers act only while the stock is nonempty, never while
        // Guard is tracking repeated stockless positions or proving a win.
        let alternate = match self.version {
            ShapeVersion::Crown => reserve::keep_courts(view, &baseline),
            ShapeVersion::Split => reserve::split_reserve(view, &baseline),
            ShapeVersion::Both => reserve::keep_courts(view, &baseline).or_else(|| reserve::split_reserve(view, &baseline)),
        };
        if let Some(action) = alternate.filter(|a| a != &baseline && view.legal_actions.contains(a)) {
            self.shape_changes += 1;
            Some(action)
        } else {
            Some(baseline)
        }
    }
}

#[derive(Clone, Debug)]
pub struct TempoGuard {
    shape: ShapeGuard,
    pub tempo_changes: usize,
}

impl TempoGuard {
    pub fn new(seed: u64) -> Self {
        Self { shape: ShapeGuard::new(seed, ShapeVersion::Both), tempo_changes: 0 }
    }
    pub fn search_watchdogs(&self) -> usize {
        self.shape.search_watchdogs()
    }
    pub fn search_changes(&self) -> usize {
        self.shape.search_changes()
    }
    pub fn stock_changes(&self) -> usize {
        self.shape.stock_changes()
    }
    pub fn shape_changes(&self) -> usize {
        self.shape.shape_changes
    }
}

impl Bot for TempoGuard {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        let baseline = self.shape.choose(view)?;
        if let Some(action) = tempo::high_run(view, &baseline).filter(|a| a != &baseline && view.legal_actions.contains(a)) {
            self.tempo_changes += 1;
            Some(action)
        } else {
            Some(baseline)
        }
    }
}

#[derive(Clone, Debug)]
pub struct BroaderTempoGuard {
    parent: TempoGuard,
    pub broader_changes: usize,
    pub broader_watchdogs: usize,
}

impl BroaderTempoGuard {
    pub fn new(seed: u64) -> Self {
        Self { parent: TempoGuard::new(seed), broader_changes: 0, broader_watchdogs: 0 }
    }
    pub fn search_watchdogs(&self) -> usize {
        self.parent.search_watchdogs() + self.broader_watchdogs
    }
    pub fn search_changes(&self) -> usize {
        self.parent.search_changes()
    }
    pub fn stock_changes(&self) -> usize {
        self.parent.stock_changes()
    }
    pub fn shape_changes(&self) -> usize {
        self.parent.shape_changes()
    }
    pub fn tempo_changes(&self) -> usize {
        self.parent.tempo_changes
    }
}

impl Bot for BroaderTempoGuard {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        let baseline = self.parent.choose(view)?;
        self.refine(view, baseline)
    }
}

impl BroaderTempoGuard {
    fn refine(&mut self, view: &Observation, baseline: Action) -> Option<Action> {
        if view.rules != RuleSet::House || view.stock_count != 0 || view.card_knowledge.hidden_count == [0, 0] {
            return Some(baseline);
        }
        let (choice, watchdog) = super::ladder_reserves::reserves_measured(view, &baseline);
        self.broader_watchdogs += usize::from(watchdog);
        let Some(choice) = choice.filter(|a| a != &baseline && view.legal_actions.contains(a)) else {
            return Some(baseline);
        };
        if matches!(view.phase, Phase::Play(Zone::Hand | Zone::Open)) {
            let p = View::new(view);
            if known_win(&p, &baseline) > 0 {
                return Some(baseline);
            }
            let key = Position::new(view);
            if let Some(search) = &mut self.parent.shape.stock.search {
                if let Some((pos, sign)) = search.guard.recent.back_mut() {
                    if *pos == key {
                        *sign = action_shape(&p, &choice);
                    }
                }
            }
        }
        self.broader_changes += 1;
        Some(choice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DealSize, Game};

    #[test]
    fn guard_is_legal_for_both_supported_sizes() {
        for size in [3, 4] {
            for seed in 0..24 {
                let mut g = Game::with_observed_setup(seed, RuleSet::House, DealSize::new(size).unwrap());
                g.start();
                let mut guard = [HouseV2::new(seed, HouseV2Profile::Guard), HouseV2::new(seed.wrapping_add(1), HouseV2Profile::Guard)];
                for _ in 0..512 {
                    if g.is_finished() {
                        break;
                    }
                    let actor = g.turn;
                    let v = g.observation();
                    assert!(v.legal_actions.contains(&g.bot_turn_with(&mut guard[actor]).unwrap()));
                }
            }
        }
    }

    #[test]
    fn varied_hidden_order_cannot_change_guard_decisions() {
        for size in [3, 4] {
            for seed in 0..32 {
                let mut g = Game::with_observed_setup(seed, RuleSet::House, DealSize::new(size).unwrap());
                g.start();
                let mut changed = g.clone();
                changed.stock.reverse();
                changed.players[0].hidden.reverse();
                changed.players[1].hidden.reverse();
                let a = g.observation();
                let b = changed.observation();
                assert_eq!(a, b);
                let mut policy = HouseV2::new(seed, HouseV2Profile::Guard);
                assert_eq!(policy.clone().choose(&a), policy.choose(&b));
            }
        }
    }
}

pub mod refill;
use refill::ReservePlay;

/// A cumulative ladder, not adaptive switching based on an opponent's identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capacity {
    DensePair,
    DenseRun,
    SeparateTens,
    ExtendedProof,
}

#[derive(Clone, Debug)]
pub struct CapacityGuard {
    pub parent: BroaderTempoGuard,
    version: Capacity,
    pub modifications: [usize; 3],
}

impl CapacityGuard {
    pub fn new(seed: u64, version: Capacity) -> Self {
        Self { parent: BroaderTempoGuard::new(seed), version, modifications: [0; 3] }
    }

    fn keep_reserve(&mut self, view: &Observation, baseline: &Action) -> Option<Action> {
        let options: &[ReservePlay] = match self.version {
            Capacity::DensePair => &[ReservePlay::DensePair],
            Capacity::DenseRun => &[ReservePlay::DensePair, ReservePlay::DenseRun],
            Capacity::SeparateTens | Capacity::ExtendedProof => &[ReservePlay::DensePair, ReservePlay::DenseRun, ReservePlay::SeparateTens],
        };
        let (index, action) =
            options.iter().enumerate().find_map(|(i, &option)| refill::propose(view, baseline, option).map(|a| (i, a)))?;
        if view.stock_count == 0 {
            // Tempo's guard just recorded this position. Never suppress
            // cycle escapes. Keep the actual, not proposed, move in memory.
            let recent = &mut self.parent.parent.shape.stock.search.as_mut()?.guard.recent;
            let position = Position::new(view);
            let public = View::new(view);
            if known_win(&public, baseline) > 0 || recent.iter().rev().skip(1).any(|(k, _)| k == &position) {
                return None;
            }
            let (last, played) = recent.back_mut()?;
            if *last != position {
                return None;
            }
            *played = action_shape(&public, &action);
        }
        self.modifications[index] += 1;
        Some(action)
    }
}

impl Bot for CapacityGuard {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        let baseline = self.parent.parent.choose(view)?;
        let action = self.keep_reserve(view, &baseline).unwrap_or(baseline);
        if self.version == Capacity::ExtendedProof {
            self.parent.refine(view, action)
        } else {
            Some(action)
        }
    }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;
    use crate::{DealSize, Game, Suit};

    #[test]
    fn override_records_real_action_but_never_overrides_revisited_positions() {
        let mut game = Game::with_observed_setup(42, RuleSet::House, DealSize::STANDARD);
        game.start();
        let mut v = game.observation();
        v.stock_count = 0;
        v.own_hand = [Rank::Eight, Rank::Eight, Rank::Two, Rank::King].into_iter().zip(Suit::ALL).map(|(r, s)| Card::new(r, s)).collect();
        v.players[v.seat].hand_count = v.own_hand.len();
        let pair = Action::Play { from: VisibleZone::Hand, slots: vec![0, 1] };
        let single = Action::Play { from: VisibleZone::Hand, slots: vec![0] };
        v.legal_actions = vec![single.clone(), pair.clone()];
        let mut bot = CapacityGuard::new(1, Capacity::DensePair);
        let insert = |b: &mut CapacityGuard| {
            b.parent.parent.shape.stock.search.as_mut().unwrap().guard.recent.push_back((Position::new(&v), Choice::Play(8, 8, 2)));
        };
        insert(&mut bot);
        assert_eq!(bot.keep_reserve(&v, &pair), Some(single));
        assert_eq!(bot.parent.parent.shape.stock.search.as_ref().unwrap().guard.recent.back().unwrap().1, Choice::Play(8, 8, 1));
        insert(&mut bot);
        assert_eq!(bot.keep_reserve(&v, &pair), None);
        assert_eq!(bot.modifications, [1, 0, 0]);
    }

    #[test]
    fn public_menu_only_for_both_deals_and_both_seats() {
        for size in [3, 4] {
            for policy in [Capacity::DensePair, Capacity::DenseRun, Capacity::SeparateTens, Capacity::ExtendedProof] {
                for seed in 0..8 {
                    let mut g = Game::with_observed_setup(seed, RuleSet::House, DealSize::new(size).unwrap());
                    g.start();
                    let mut bots = [CapacityGuard::new(10, policy), CapacityGuard::new(30, policy)];
                    for _ in 0..512 {
                        if g.is_finished() {
                            break;
                        }
                        let v = g.observation();
                        let mut changed = g.clone();
                        changed.stock.reverse();
                        for player in &mut changed.players {
                            player.hidden.reverse();
                        }
                        let b = &mut bots[g.turn];
                        let before = b.clone().choose(&changed.observation());
                        let played = g.bot_turn_with(b).unwrap();
                        assert!(v.legal_actions.contains(&played));
                        assert_eq!(before, Some(played));
                    }
                }
            }
        }
    }
}

impl CapacityGuard {
    /// Record the move actually chosen by the experimental wrapper.
    pub(crate) fn reconcile_choice(&mut self, view: &Observation, action: &Action) {
        if view.stock_count != 0 || !matches!(view.phase, Phase::Play(Zone::Hand | Zone::Open)) {
            return;
        }
        let Some(search) = self.parent.parent.shape.stock.search.as_mut() else {
            return;
        };
        let key = Position::new(view);
        if let Some((pos, sign)) = search.guard.recent.back_mut() {
            if *pos == key {
                *sign = action_shape(&View::new(view), action);
            }
        }
    }
}
