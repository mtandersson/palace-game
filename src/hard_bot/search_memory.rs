//! Observer-safe move ordering across consecutive turns, never reused search values.
//!
//! Create one memory per seat and match; reset on redeal. Invoke at every turn
//! for that seat, in order (a retained turn counts). A result is a legal move
//! ordering hint, not a recommendation to skip the current search.
use crate::{
    bot::{
        Action, Observation, Phase, PlayerView, PublicEvent, RevealSource, VisibleZone,
        HISTORY_LIMIT,
    },
    Card, RuleSet,
};
use std::time::{Duration, Instant};

const MAX_LINES: usize = 16;
// With no stock, an opponent can retain its turn only by clearing. At most
// four ten clears and twelve four-card clears are possible. Up to two public
// events per action, plus our prior action and the opponent's final response.
const MAX_NEW_EVENTS: usize = 2 * (4 + 12 + 2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum MoveKey {
    Play(VisibleZone, u64),
    Gamble,
    PickUp,
    Pass,
    BlindSlot(usize),
}

fn mask(cards: impl IntoIterator<Item = Card>) -> u64 {
    cards
        .into_iter()
        .fold(0, |mask, card| mask | (1 << card.deck_index()))
}

impl MoveKey {
    fn from_legal(view: &Observation, action: &Action) -> Option<Self> {
        match action {
            Action::Play { from, slots } => {
                let row = match from {
                    VisibleZone::Hand => &view.own_hand,
                    VisibleZone::Open => &view.players.get(view.seat)?.open,
                };
                let set = slots
                    .iter()
                    .try_fold(0u64, |set, &i| Some(set | (1 << row.get(i)?.deck_index())))?;
                Some(Self::Play(*from, set))
            }
            Action::Gamble => Some(Self::Gamble),
            Action::PickUp => Some(Self::PickUp),
            Action::Pass => Some(Self::Pass),
            Action::RevealBlind { slot } => Some(Self::BlindSlot(*slot)),
        }
    }

    fn starts(self, event: &PublicEvent, actor: usize) -> bool {
        match (self, event) {
            (Self::Play(expected, set), PublicEvent::Played { seat, from, cards }) => {
                *seat == actor && *from == expected && mask(cards.iter().copied()) == set
            }
            (
                Self::Gamble,
                PublicEvent::Revealed {
                    seat,
                    from: RevealSource::Stock,
                    ..
                },
            )
            | (
                Self::BlindSlot(_),
                PublicEvent::Revealed {
                    seat,
                    from: RevealSource::Blind,
                    ..
                },
            )
            | (Self::PickUp, PublicEvent::PickedUp { seat, .. })
            | (Self::Pass, PublicEvent::Passed { seat }) => *seat == actor,
            _ => false,
        }
    }
}

fn eligible(view: &Observation) -> bool {
    view.seat < 2
        && view.rules == RuleSet::House
        && view.stock_count == 0
        && matches!(view.phase, Phase::Play(_))
        && view.winner.is_none()
        && !view.legal_actions.is_empty()
}

// No opponent/hidden identities or hypothesized ownership. The only face
// identities here are exactly those visible at this seat's projected turn.
#[derive(PartialEq, Eq)]
struct VisiblePosition {
    seat: usize,
    phase: Phase,
    own_hand: u64,
    players: [PlayerView; 2],
    pile: Vec<Card>,
    discarded_count: usize,
}

impl VisiblePosition {
    fn of(view: &Observation) -> Self {
        Self {
            seat: view.seat,
            phase: view.phase,
            own_hand: mask(view.own_hand.iter().copied()),
            players: view.players.clone(),
            pile: view.pile.clone(),
            discarded_count: view.discarded_count,
        }
    }
}

/// A hypothetical *public* transition transcript and one later same-seat choice.
/// Use speculative observations produced solely from the policy's own view.
/// Search scores, outcomes, private allocations and blind choices are not stored.
pub struct RerootHint {
    events: Vec<PublicEvent>,
    position: VisiblePosition,
    next: MoveKey,
    depth: usize,
}

impl RerootHint {
    fn same_line(&self, other: &Self) -> bool {
        self.events == other.events && self.position == other.position && self.next == other.next
    }

    pub fn new(
        events: Vec<PublicEvent>,
        later: &Observation,
        action: &Action,
        depth: usize,
    ) -> Option<Self> {
        if !eligible(later)
            || events.is_empty()
            || events.len() > MAX_NEW_EVENTS
            || !later.legal_actions.contains(action)
        {
            return None;
        }
        let next = MoveKey::from_legal(later, action)?;
        // A hypothetical blind slot's address is not a robust preference.
        if matches!(next, MoveKey::BlindSlot(_) | MoveKey::Gamble) {
            return None;
        }
        Some(Self {
            events,
            position: VisiblePosition::of(later),
            next,
            depth,
        })
    }
}

/// Observe real runner depth and time separately for warm and cold turns.
/// These counters describe hint handling only and reveal no speculative cards.
#[derive(Clone, Copy, Debug, Default)]
pub struct HintStats {
    pub attempts: u64,
    pub hits: u64,
    pub ambiguous_or_gap: u64,
    pub divergence: u64,
    pub last_hit_depth: Option<usize>,
    pub elapsed: Duration,
}

#[derive(Default)]
pub struct HintMemory {
    seat: Option<usize>,
    history: Vec<PublicEvent>,
    lines: Vec<RerootHint>,
    stats: HintStats,
}

impl HintMemory {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    pub fn stats(&self) -> HintStats {
        self.stats
    }

    pub fn remember(
        &mut self,
        view: &Observation,
        selected_action: &Action,
        hints: impl IntoIterator<Item = RerootHint>,
    ) {
        self.lines.clear();
        // Keep the seat binding until an explicit reset on a new match.
        if !eligible(view)
            || self.seat.is_some_and(|seat| seat != view.seat)
            || !view.legal_actions.contains(selected_action)
        {
            return;
        }
        let Some(selected) = MoveKey::from_legal(view, selected_action) else {
            return;
        };
        self.seat = Some(view.seat);
        self.history.clone_from(&view.history);
        for hint in hints.into_iter().take(MAX_LINES * 4) {
            if hint.position.seat != view.seat || !selected.starts(&hint.events[0], view.seat) {
                continue;
            }
            if let Some(same) = self.lines.iter_mut().find(|line| line.same_line(&hint)) {
                same.depth = same.depth.max(hint.depth);
            } else if self.lines.len() < MAX_LINES {
                self.lines.push(hint);
            }
        }
    }

    pub fn move_hint(&mut self, view: &Observation) -> Option<Action> {
        let start = Instant::now();
        self.stats.last_hit_depth = None;
        let result = self.reroot(view);
        self.stats.elapsed += start.elapsed();
        result
    }

    fn reroot(&mut self, view: &Observation) -> Option<Action> {
        if !eligible(view) || self.seat != Some(view.seat) {
            self.lines.clear();
            return None;
        }
        if self.lines.is_empty() {
            return None;
        }
        self.stats.attempts += 1;
        let Some(delta) = event_delta(&self.history, &view.history) else {
            self.stats.ambiguous_or_gap += 1;
            self.lines.clear();
            return None;
        };
        if delta.is_empty() {
            return None;
        }
        let position = VisiblePosition::of(view);
        let mut best = None::<(usize, Action)>;
        let mut matched = false;
        self.lines.retain_mut(|hint| {
            if !hint.events.starts_with(delta) {
                return false;
            }
            if hint.events.len() > delta.len() {
                hint.events.drain(..delta.len());
                matched = true;
                return true;
            }
            if hint.position == position {
                if let Some(action) = view
                    .legal_actions
                    .iter()
                    .find(|action| MoveKey::from_legal(view, action) == Some(hint.next))
                {
                    matched = true;
                    if best.as_ref().is_none_or(|(depth, _)| hint.depth > *depth) {
                        best = Some((hint.depth, action.clone()));
                    }
                }
            }
            false
        });
        self.history.clone_from(&view.history);
        if !matched {
            self.stats.divergence += 1;
        }
        best.map(|(depth, action)| {
            self.stats.hits += 1;
            self.stats.last_hit_depth = Some(depth);
            action
        })
    }
}

/// Find a *unique* retained-history alignment by accounting for ring eviction.
/// Matching the longest common suffix alone would be unsound for repeated plays.
fn event_delta<'a>(old: &[PublicEvent], current: &'a [PublicEvent]) -> Option<&'a [PublicEvent]> {
    if old.len() > HISTORY_LIMIT || current.len() > HISTORY_LIMIT {
        return None;
    }
    let mut origin = None;
    for advanced in 0..=MAX_NEW_EVENTS.min(current.len()) {
        if (old.len() + advanced).min(HISTORY_LIMIT) != current.len() {
            continue;
        }
        let common = current.len() - advanced;
        if old.get(old.len().checked_sub(common)?..) != Some(&current[..common]) {
            continue;
        }
        if origin.replace(common).is_some() {
            return None;
        }
    }
    origin.map(|start| &current[start..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DealSize, Game, Rank, Suit};

    fn c(rank: Rank, suit: Suit) -> Card {
        Card::new(rank, suit)
    }

    fn game() -> Game {
        use Rank::*;
        use Suit::*;
        let mut g = Game::with_rules(1, RuleSet::House, DealSize::STANDARD);
        g.setup = false;
        g.turn = 0;
        g.stock.clear();
        g.players[0].hand = vec![c(Three, Spades), c(Six, Diamonds), c(Seven, Clubs)];
        g.players[1].hand = vec![c(Five, Spades), c(Four, Hearts)];
        g
    }

    fn first_play(g: &Game, rank: Rank) -> Action {
        let v = g.observation();
        let card = v.own_hand.iter().find(|c| c.rank == rank).unwrap();
        v.legal_actions
            .iter()
            .find(|a| {
                MoveKey::from_legal(&v, a) == Some(MoveKey::Play(VisibleZone::Hand, mask([*card])))
            })
            .unwrap()
            .clone()
    }

    fn predict(g: &Game, played: &Action, reply: &Action) -> (Game, RerootHint) {
        let mut sim = g.clone();
        sim.history.clear();
        assert!(sim.apply_action(played));
        assert!(sim.apply_action(reply));
        let next = first_play(&sim, Rank::Seven);
        let v = sim.observation();
        let hint = RerootHint::new(v.history.clone(), &v, &next, 7).unwrap();
        (sim, hint)
    }

    #[test]
    fn exact_reroot_remaps_physical_cards_to_the_live_slot() {
        let mut g = game();
        // Ensure the successful case goes through saturated history.
        for _ in 1..HISTORY_LIMIT {
            g.record_public(PublicEvent::Passed { seat: 1 });
        }
        g.record_public(PublicEvent::Passed { seat: 0 });
        let played = first_play(&g, Rank::Three);
        let reply = Action::Play {
            from: VisibleZone::Hand,
            slots: vec![0],
        };
        let (_, hint) = predict(&g, &played, &reply);
        let (_, mut duplicate) = predict(&g, &played, &reply);
        duplicate.depth = 2;
        let mut mem = HintMemory::new();
        mem.remember(&g.observation(), &played, [duplicate, hint]);
        assert_eq!(mem.lines.len(), 1);

        assert!(g.apply_action(&played) && g.apply_action(&reply));
        g.players[0].hand.reverse();
        assert_eq!(
            mem.move_hint(&g.observation()),
            Some(first_play(&g, Rank::Seven))
        );
        assert_eq!(mem.stats().hits, 1);
        assert_eq!(mem.stats().last_hit_depth, Some(7));
    }

    #[test]
    fn opponent_divergence_and_different_reveals_discard_hypothetical_lines() {
        let mut g = game();
        let played = first_play(&g, Rank::Three);
        let reply = Action::Play {
            from: VisibleZone::Hand,
            slots: vec![0],
        };
        let (_, hint) = predict(&g, &played, &reply);
        let mut mem = HintMemory::new();
        mem.remember(&g.observation(), &played, [hint]);
        assert!(g.apply_action(&played));
        assert!(g.apply_action(&Action::Play {
            from: VisibleZone::Hand,
            slots: vec![1]
        }));
        assert_eq!(mem.move_hint(&g.observation()), None);
        assert_eq!(mem.stats().divergence, 1);

        // A blind reveal discloses a face, not the underlying slot/ordering.
        // Equal geometry but a different shown suit must still kill the line.
        let mut live = game();
        live.players[1].hand.clear();
        live.players[1].open.clear();
        live.players[1].hidden = vec![c(Rank::Five, Suit::Hearts), c(Rank::Two, Suit::Hearts)];
        let mut sim = live.clone();
        sim.players[1].hidden[0] = c(Rank::Five, Suit::Diamonds);
        let blind = Action::RevealBlind { slot: 0 };
        let (_, hint) = predict(&sim, &played, &blind);
        mem.reset();
        mem.remember(&live.observation(), &played, [hint]);
        assert!(live.apply_action(&played) && live.apply_action(&blind));
        assert_eq!(mem.move_hint(&live.observation()), None);
        assert_eq!(mem.stats().divergence, 1);
    }

    #[test]
    fn wrong_seat_redeal_or_no_legal_match_does_not_use_a_hint() {
        let mut g = game();
        let played = first_play(&g, Rank::Three);
        let reply = Action::Play {
            from: VisibleZone::Hand,
            slots: vec![0],
        };
        let (future, hint) = predict(&g, &played, &reply);
        let mut mem = HintMemory::new();
        mem.remember(&g.observation(), &played, [hint]);
        let mut next = future.observation();
        next.legal_actions = vec![Action::PickUp];
        assert_eq!(mem.move_hint(&next), None);

        let (_, hint) = predict(&g, &played, &reply);
        mem.remember(&g.observation(), &played, [hint]);
        assert!(g.apply_action(&played));
        assert_eq!(mem.move_hint(&g.observation()), None);
        assert!(g.apply_action(&reply));
        assert_eq!(mem.move_hint(&g.observation()), None);

        mem.reset();
        assert_eq!(mem.stats().attempts, 0);
        assert_eq!(mem.move_hint(&future.observation()), None);
    }

    #[test]
    fn identical_public_views_do_not_depend_on_unseen_cards() {
        let mut first = game();
        let mut second = first.clone();
        first.players[1].hidden.reverse();
        // Vary own face-down identities only; the engine's public view is
        // equal at both queries. The capture code never reads a Game.
        second.players[0].hidden.swap(0, 1);
        let mut decisions = Vec::new();
        for mut g in [first, second] {
            let played = first_play(&g, Rank::Three);
            let reply = Action::Play {
                from: VisibleZone::Hand,
                slots: vec![0],
            };
            let (_, hint) = predict(&g, &played, &reply);
            let mut mem = HintMemory::new();
            mem.remember(&g.observation(), &played, [hint]);
            assert!(g.apply_action(&played) && g.apply_action(&reply));
            let view = g.observation();
            decisions.push((mem.move_hint(&view), view));
        }
        assert_eq!(decisions[0], decisions[1]);
        assert!(decisions[0].0.is_some());
    }

    #[test]
    fn repeated_tail_cannot_be_rerooted_by_picking_the_longest_suffix() {
        let old = vec![PublicEvent::Passed { seat: 0 }; HISTORY_LIMIT];
        assert_eq!(event_delta(&old, &old), None);
        let a = vec![PublicEvent::Passed { seat: 0 }; HISTORY_LIMIT - 1];
        let b = vec![PublicEvent::Passed { seat: 0 }; HISTORY_LIMIT - 2];
        assert_eq!(event_delta(&a, &b), None);
    }
}
