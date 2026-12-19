//! The qualified stage-four House search. Its only live input is an observation.
use super::search_memory::{HintMemory, RerootHint};
use crate::{
    bot::{
        house_ladder::{CapacityGuard, HouseV2, HouseV2Profile},
        Action, Bot, Observation, Phase, PublicEvent, VisibleZone,
    },
    counting::{Concealed, PublicMemory},
    Card, DealSize, Game, Player, RuleSet,
};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const SEARCH_TIME: Duration = Duration::from_millis(75);
const WORLDS_PER_BATCH: usize = 12;
const MAX_UNKNOWN: usize = 6;

thread_local! {
    static INCUMBENT_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Only the new Hard caller sets a deadline; the archived Medium retains
/// the incumbent policy's own watchdog and behavior.
pub(crate) fn incumbent_has_time() -> bool {
    INCUMBENT_DEADLINE.with(|at| at.get().is_none_or(|t| Instant::now() < t))
}

fn bounded_incumbent<T>(deadline: Instant, choose: impl FnOnce() -> T) -> T {
    struct Reset(Option<Instant>);
    impl Drop for Reset {
        fn drop(&mut self) {
            INCUMBENT_DEADLINE.with(|d| d.set(self.0));
        }
    }
    let _reset = Reset(INCUMBENT_DEADLINE.with(|d| d.replace(Some(deadline))));
    choose()
}

/// A legal gamble to open after a public clear or opponent pickup.
fn public_relead(view: &Observation) -> bool {
    view.rules == RuleSet::House
        && view.stock_count != 0
        && view.pile.is_empty()
        && view.legal_actions.contains(&Action::Gamble)
        && view.legal_actions.iter().any(|a| {
            matches!(
                a,
                Action::Play {
                    from: VisibleZone::Hand,
                    ..
                }
            )
        })
        && match view.history.last() {
            Some(PublicEvent::Cleared { seat, .. }) => *seat == view.seat,
            Some(PublicEvent::PickedUp { seat, .. }) => *seat != view.seat,
            _ => false,
        }
}

pub(super) struct Search {
    incumbent: CapacityGuard,
    random: u64,
    hints: HintMemory,
}

impl Search {
    pub(super) fn new(incumbent: CapacityGuard, seed: u64) -> Self {
        Self {
            incumbent,
            random: seed ^ 0x6ab63eff24bb5c71,
            hints: HintMemory::new(),
        }
    }

    pub(super) fn choose(&mut self, view: &Observation) -> Option<Action> {
        self.choose_until(view, Instant::now() + SEARCH_TIME - SEARCH_TIME / 20)
    }

    fn choose_until(&mut self, view: &Observation, expires: Instant) -> Option<Action> {
        let hint = self.hints.move_hint(view);
        let post_clear = public_relead(view);
        let fallback = if Instant::now() >= expires {
            view.legal_actions.first().cloned()?
        } else {
            bounded_incumbent(expires, || self.incumbent.choose(view))?
        };
        if Instant::now() >= expires
            || view.legal_actions.len() <= 1
            || view
                .legal_actions
                .iter()
                .all(|a| matches!(a, Action::RevealBlind { .. }))
            || !(post_clear
                || (view.stock_count == 0 && view.card_knowledge.unknown.len() <= MAX_UNKNOWN))
        {
            return Some(fallback);
        }
        let Some(world_model) = Worlds::new(view) else {
            return Some(fallback);
        };
        let mut options = vec![fallback.clone()];
        options.extend(
            view.legal_actions
                .iter()
                .filter(|a| **a != fallback)
                .cloned(),
        );
        if let Some(i) = hint.and_then(|hint| options.iter().position(|a| *a == hint)) {
            if i > 1 {
                let preferred = options.remove(i);
                options.insert(1, preferred);
            }
        }

        // A visible last-card win needs no guesses about concealed cards.
        let own = &view.players[view.seat];
        if view.stock_count == 0 && own.hidden_count == 0 {
            if let Some(win) = options.iter().find(|action| match action {
                Action::Play {
                    from: VisibleZone::Hand,
                    slots,
                } => own.open.is_empty() && slots.len() == own.hand_count,
                Action::Play {
                    from: VisibleZone::Open,
                    slots,
                } => slots.len() == own.open.len(),
                _ => false,
            }) {
                self.incumbent.reconcile_choice(view, win);
                return Some(win.clone());
            }
        }

        let mut selected = 0;
        let mut horizon = 1;
        let mut totals = vec![0.0; options.len()];
        let mut squared = vec![0.0; options.len()];
        let mut long_batches = 0usize;
        let mut best_lines = Vec::new();
        let collect_hints = view.stock_count == 0;
        'search: loop {
            let mut values = vec![0.0; options.len()];
            let mut per_world_diff_sq = vec![0.0; options.len()];
            let mut any_frontier = false;
            let mut lines: Vec<Vec<_>> = (0..options.len()).map(|_| Vec::new()).collect();
            for _ in 0..WORLDS_PER_BATCH {
                if Instant::now() >= expires {
                    break 'search;
                }
                let s = split(&mut self.random);
                let Some(world) = world_model.sample(s) else {
                    break 'search;
                };
                let mut reference_world_value = 0.0;
                for (i, action) in options.iter().enumerate() {
                    let collect = collect_hints && horizon >= 2;
                    let Some((value, suggestion, frontier)) = trajectory(
                        world.clone(),
                        action,
                        view.seat,
                        horizon,
                        s,
                        expires,
                        collect,
                    ) else {
                        break 'search;
                    };
                    any_frontier |= frontier;
                    values[i] += value;
                    if i == 0 {
                        reference_world_value = value;
                    }
                    per_world_diff_sq[i] += (value - reference_world_value).powi(2);
                    if let Some(suggestion) = suggestion {
                        lines[i].push(suggestion);
                    }
                }
            }
            // Only a completed comparison of identical possible worlds
            // against every legal root action can replace the fallback.
            if Instant::now() >= expires {
                break;
            }
            let denom = if horizon < 8 && any_frontier {
                long_batches = 0;
                totals.clone_from(&values);
                squared.clone_from(&per_world_diff_sq);
                WORLDS_PER_BATCH
            } else {
                if long_batches == 0 {
                    totals.fill(0.);
                    squared.fill(0.);
                }
                long_batches += 1;
                for (sum, v) in totals.iter_mut().zip(values) {
                    *sum += v;
                }
                for (sum, v) in squared.iter_mut().zip(per_world_diff_sq) {
                    *sum += v;
                }
                WORLDS_PER_BATCH * long_batches
            };
            let eligible = |i: usize| {
                if denom < 24 {
                    return false;
                }
                let n = denom as f64;
                let diff = totals[i] - totals[0];
                let mean = diff / n;
                let paired_std_error =
                    ((squared[i] - diff * diff / n).max(0.) / ((n - 1.) * n)).sqrt();
                // Conservative override heuristic, not a significance test.
                mean >= 0.06 && mean - 2.5 * paired_std_error > 0.02
            };
            selected = (0..totals.len()).fold(0, |best, i| {
                if totals[i] > totals[best] + 1e-12 && eligible(i) {
                    i
                } else {
                    best
                }
            });
            best_lines = std::mem::take(&mut lines[selected]);
            if any_frontier {
                horizon = horizon.saturating_mul(2);
            }
        }
        let action = options[selected].clone();
        self.incumbent.reconcile_choice(view, &action);
        self.hints.remember(view, &action, best_lines);
        Some(action)
    }
}

fn split(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

struct Worlds<'a> {
    view: &'a Observation,
    eligible: u64,
    size: DealSize,
}

impl<'a> Worlds<'a> {
    fn new(v: &'a Observation) -> Option<Self> {
        if v.rules != RuleSet::House || !matches!(v.phase, Phase::Play(_)) || v.seat > 1 {
            return None;
        }
        let k = &v.card_knowledge;
        if k.stock_count != v.stock_count
            || k.hidden_count != v.players.each_ref().map(|p| p.hidden_count)
            || k.unknown.len()
                != v.stock_count + k.hidden_count.iter().sum::<usize>() + k.unknown_opponent_hand
            || k.known_opponent_hand.len() + k.unknown_opponent_hand
                != v.players[1 - v.seat].hand_count
            || v.own_hand.len() != v.players[v.seat].hand_count
            || k.pile != v.pile
            || k.cleared.len() != v.discarded_count
        {
            return None;
        }
        let mut all = 0;
        for c in v
            .own_hand
            .iter()
            .chain(&k.known_opponent_hand)
            .chain(&k.unknown)
            .chain(v.players.iter().flat_map(|p| &p.open))
            .chain(&v.pile)
            .chain(&k.cleared)
        {
            let b = bit(c);
            if all & b != 0 {
                return None;
            }
            all |= b;
        }
        if all.count_ones() as usize != Card::DECK_SIZE {
            return None;
        }
        let eligible = k
            .odds(Concealed::OpponentHand)
            .iter()
            .fold(0, |mask, p| mask | bit(&p.card));
        if (eligible.count_ones() as usize) < k.unknown_opponent_hand {
            return None;
        }
        // While stock remains there can be no face-down plays. Once empty,
        // n cannot affect simulated successors via refill.
        let n = k.hidden_count.iter().copied().max().unwrap_or(0);
        let size = if v.stock_count == 0 {
            DealSize::STANDARD
        } else {
            DealSize::new(n.try_into().ok()?)?
        };
        Some(Self {
            view: v,
            eligible,
            size,
        })
    }

    fn sample(&self, mut rng: u64) -> Option<Game> {
        let v = self.view;
        let k = &v.card_knowledge;
        let mut deck = k.unknown.clone();
        for i in (1..deck.len()).rev() {
            let j = crate::choose(&mut rng, i + 1);
            deck.swap(i, j);
        }
        let mut players: [Player; 2] = std::array::from_fn(|i| Player {
            open: v.players[i].open.clone(),
            ..Default::default()
        });
        players[v.seat].hand.clone_from(&v.own_hand);
        let rival = 1 - v.seat;
        players[rival].hand.clone_from(&k.known_opponent_hand);
        let mut need = k.unknown_opponent_hand;
        deck.retain(|c| {
            if need > 0 && self.eligible & bit(c) != 0 {
                players[rival].hand.push(*c);
                need -= 1;
                false
            } else {
                true
            }
        });
        if need != 0 {
            return None;
        }
        for i in 0..2 {
            players[i].hidden.extend(deck.drain(..k.hidden_count[i]));
        }
        let mut memory = PublicMemory::default();
        memory.picked_up(rival, &k.known_opponent_hand);
        // Keep only remembered own possessions from the public suffix.
        // Old knowledge that cannot be reconstructed is omitted, not guessed.
        let mut exposed = Vec::new();
        for event in &v.history {
            match event {
                PublicEvent::PickedUp { seat, cards } if *seat == v.seat => exposed.extend(cards),
                PublicEvent::Played { seat, cards, .. } if *seat == v.seat => {
                    exposed.retain(|c| !cards.contains(c))
                }
                _ => {}
            }
        }
        exposed.sort_unstable_by_key(|card| card.deck_index());
        exposed.dedup();
        exposed.retain(|c| v.own_hand.contains(c));
        memory.picked_up(v.seat, &exposed);
        let mut g = Game {
            players,
            stock: deck,
            pile: v.pile.clone(),
            turn: v.seat,
            winner: None,
            setup: false,
            last_card: v.pile.last().copied(),
            rules: v.rules,
            deal_size: self.size,
            discarded: k.cleared.clone(),
            memory,
            setup_stacked: false,
            empty_slots: 0, setup_extras: Vec::new(),
            observer_setup: None,
            rng,
            forced_lead: None,
            stock_relead: public_relead(v),
            history: v.history.iter().cloned().collect(),
            repetitions: Default::default(),
        };
        if v.history.is_empty() && v.pile.is_empty() && g.legal_actions() != v.legal_actions {
            g.forced_lead = v.legal_actions.iter().find_map(|action| match action {
                Action::Play {
                    from: VisibleZone::Hand,
                    slots,
                } => slots
                    .iter()
                    .filter_map(|&i| v.own_hand.get(i).map(|c| c.rank))
                    .min(),
                _ => None,
            });
        }
        if g.legal_actions() != v.legal_actions {
            return None;
        }
        // Start fresh at the sampled state, never import private repetition
        // counts from the live game or pass them to a policy.
        g.record_endgame_position();
        Some(g)
    }
}

fn bit(c: &Card) -> u64 {
    1 << c.deck_index()
}

fn add_events(g: &Game, a: &Action, events: &mut Vec<PublicEvent>) {
    // All action effects are already settled at the boundary. A play or
    // reveal can append one additional Cleared or PickedUp event. A
    // direct pickup itself appends exactly one.
    let pair = matches!(g.history.back(), Some(PublicEvent::Cleared { .. }))
        || (matches!(a, Action::RevealBlind { .. } | Action::Gamble)
            && matches!(g.history.back(), Some(PublicEvent::PickedUp { .. })));
    events.extend(
        g.history
            .iter()
            .skip(g.history.len().saturating_sub(if pair { 2 } else { 1 }))
            .cloned(),
    );
}

fn trajectory(
    mut g: Game,
    action: &Action,
    root: usize,
    horizon: usize,
    seed: u64,
    expires: Instant,
    collect: bool,
) -> Option<(f64, Option<RerootHint>, bool)> {
    if Instant::now() >= expires || !g.apply_action(action) {
        return None;
    }
    let mut plies = 1;
    let mut events = Vec::new();
    let mut waiting = collect;
    let mut hint = None;
    if waiting {
        add_events(&g, action, &mut events);
    }
    // Simulated rival observes its own sampled hand but never this actor's
    // authoritative hand; likewise its hidden row is never passed to a bot.
    let mut bots = [
        HouseV2::new(seed ^ 0xa72338, HouseV2Profile::Guard),
        HouseV2::new(seed ^ 0x924e43, HouseV2Profile::Guard),
    ];
    for _ in 1..horizon {
        if g.is_finished() {
            break;
        }
        if Instant::now() >= expires {
            return None;
        }
        let i = g.turn;
        if waiting && i == root {
            let view = g.observation();
            let selected = bots[i].choose(&view)?;
            hint = RerootHint::new(std::mem::take(&mut events), &view, &selected, plies);
            if !g.apply_action(&selected) {
                return None;
            }
            waiting = false;
        } else {
            let selected = g.bot_turn_with(&mut bots[i]).ok()?;
            if waiting {
                add_events(&g, &selected, &mut events);
            }
        }
        plies += 1;
    }
    if Instant::now() >= expires {
        return None;
    }
    Some((score(&g, root), hint, !g.is_finished()))
}

fn score(g: &Game, root: usize) -> f64 {
    if let Some(i) = g.winner {
        return if i == root { 1. } else { -1. };
    }
    if g.is_draw() {
        return 0.;
    }
    let mass = |p: &Player| p.hand.len() + p.open.len() + p.hidden.len();
    let delta = (mass(&g.players[1 - root]) as f64 - mass(&g.players[root]) as f64) / 8.;
    // An estimate from public counts, not a proof or a value from the
    // simulated opponent's private ranks. Wins/losses dominate estimates.
    let baseline = 0.65 * delta / (1. + delta.abs());
    // Public stage and amount of burden alone. In particular do not compare
    // either sampled private hand's quality or a face-down row's identities.
    let reserve_stage = |p: &Player| f64::from(p.hand.is_empty() && p.open.is_empty());
    let stage = (reserve_stage(&g.players[root]) - reserve_stage(&g.players[1 - root])) * 0.055;
    let lead = if g.turn == root { 0.015 } else { -0.015 };
    baseline + stage + lead
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hard_bot::setup;

    fn deal(seed: u64, n: u8) -> Game {
        setup::fixture(seed, n, ["deep"; 2]).0
    }

    #[test]
    fn sample_preserves_setup_and_does_not_depend_on_live_hidden_order() {
        for size in [3, 4] {
            for seed in 0..24 {
                let game = deal(seed, size);
                let mut reordered = game.clone();
                reordered.stock.reverse();
                for p in &mut reordered.players {
                    p.hidden.reverse();
                }
                let view = game.observation();
                let same_view = reordered.observation();
                assert_eq!(view, same_view);
                let first = Worlds::new(&view).unwrap().sample(seed).unwrap();
                let second = Worlds::new(&same_view).unwrap().sample(seed).unwrap();
                assert_eq!(first.stock, second.stock);
                assert_eq!(first.legal_actions(), view.legal_actions);
                assert_eq!(first.players[view.seat].hand, view.own_hand);
                assert_eq!(
                    first.players.each_ref().map(|p| &p.hidden),
                    second.players.each_ref().map(|p| &p.hidden)
                );
            }
        }
    }

    #[test]
    fn sample_preserves_house_stock_relead_after_opponent_pickup() {
        for size in [3, 4] {
            let mut found = false;
            for seed in 0..50 {
                let mut game = deal(seed, size);
                let Some(play) = game
                    .legal_actions()
                    .into_iter()
                    .find(|a| matches!(a, Action::Play { .. }))
                else {
                    continue;
                };
                if !game.apply_action(&play) || !game.apply_action(&Action::PickUp) {
                    continue;
                }
                let view = game.observation();
                if !public_relead(&view) {
                    continue;
                }
                let worlds = Worlds::new(&view).unwrap();
                for j in 0..24 {
                    let sampled = worlds.sample(j).unwrap();
                    assert_eq!(sampled.legal_actions(), view.legal_actions);
                    assert!(sampled.legal_actions().contains(&Action::Gamble));
                }
                found = true;
                break;
            }
            assert!(found, "could not fixture the House pickup re-lead");
        }
    }

    #[test]
    fn expired_budget_still_returns_a_legal_move() {
        let view = deal(5, 3).observation();
        let mut bot = Search::new(setup::policy("deep", view.seat), 9);
        let action = bot.choose_until(&view, Instant::now()).unwrap();
        assert_eq!(Some(&action), view.legal_actions.first());
    }

    #[test]
    fn plays_the_incumbent_move_before_the_search_trigger() {
        for n in [3, 4] {
            for seed in 0..16 {
                let view = deal(seed, n).observation();
                assert!(!public_relead(&view) && view.stock_count > 0);
                let mut bot = Search::new(setup::policy("deep", view.seat), 1);
                assert_eq!(
                    bot.choose(&view),
                    setup::policy("deep", view.seat).choose(&view)
                );
            }
        }
    }
}
