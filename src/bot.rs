//! Policy interface for ordinary bots; the engine owns law, hidden cards and outcomes.
// The tested L13 dependency chain.
pub(crate) mod house_ladder;
mod standard_medium;
pub use standard_medium::StandardMedium;
mod ladder_endgame;
mod ladder_reserves;
use super::{choose, reserve_value, Card, Game, Rank, ReserveValue, RuleSet, Zone};
use crate::counting::CardKnowledge;

/// Maximum number of recent public events in a policy observation.
pub const HISTORY_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Setup,
    Play(Zone),
    Finished,
}

/// A zone whose cards the acting player is allowed to see.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VisibleZone {
    Hand,
    Open,
}

/// A legal action identifies current slot indices, never private card IDs.
/// Visible selections use strictly increasing indices. Blind slots are
/// zero-based public positions, not card identities or stable handles.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    Play { from: VisibleZone, slots: Vec<usize> },
    RevealBlind { slot: usize },
    Gamble,
    PickUp,
    Pass,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevealSource {
    Blind,
    Stock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClearReason {
    Ten,
    FourOfAKind,
}

/// No secret draws, private swaps, hidden identities or blind slot IDs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublicEvent {
    Played { seat: usize, from: VisibleZone, cards: Vec<Card> },
    Revealed { seat: usize, from: RevealSource, card: Card, accepted: bool },
    PickedUp { seat: usize, cards: Vec<Card> },
    Passed { seat: usize },
    Cleared { seat: usize, reason: ClearReason, count: usize },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerView {
    pub open: Vec<Card>,
    pub hand_count: usize,
    pub hidden_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation {
    /// Current acting seat; owns the only hand with exposed identities.
    pub seat: usize,
    pub phase: Phase,
    pub rules: RuleSet,
    pub winner: Option<usize>,
    pub own_hand: Vec<Card>,
    pub players: [PlayerView; 2],
    pub stock_count: usize,
    pub pile: Vec<Card>,
    pub discarded_count: usize,
    pub history: Vec<PublicEvent>,
    pub legal_actions: Vec<Action>,
    /// Same counting projection shown to a human in this seat, never their opponent’s private information.
    pub card_knowledge: CardKnowledge,
}

impl Observation {
    /// The acting seat's own face-up cards in one zone, in slot order.
    pub fn own_row(&self, from: VisibleZone) -> &[Card] {
        match from {
            VisibleZone::Hand => &self.own_hand,
            VisibleZone::Open => &self.players[self.seat].open,
        }
    }

    /// Whether the visible, remembered and unknown cards together are the
    /// whole deck, each card exactly once. Reject other views before
    /// reconstructing a position from one.
    pub(crate) fn accounts_for_deck(&self) -> bool {
        let known = &self.card_knowledge;
        let mut seen = 0u64;
        let distinct = self
            .own_hand
            .iter()
            .chain(self.players.iter().flat_map(|p| &p.open))
            .chain(&known.known_opponent_hand)
            .chain(&known.unknown)
            .chain(&known.cleared)
            .chain(&self.pile)
            .all(|card| {
                let bit = 1u64 << card.deck_index();
                let new = seen & bit == 0;
                seen |= bit;
                new
            });
        distinct && seen.count_ones() as usize == Card::DECK_SIZE
    }
}

/// A synchronous policy. The menu uses one suit representative per straight;
/// the engine validates all proposals, including suit-equivalent runs.
pub trait Bot {
    fn choose(&mut self, view: &Observation) -> Option<Action>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BotTurnError {
    NoLegalActions,
    NoDecision,
    IllegalAction(Action),
}

/// Ordinary baseline: use the weakest legal rank, play as many as possible
/// of that rank, gamble before picking up, choose blind slots uniformly.
#[derive(Clone, Debug)]
pub struct HeuristicBot {
    pub(crate) rng: u64,
}

impl HeuristicBot {
    pub fn new(seed: u64) -> Self {
        Self { rng: seed }
    }
}

impl Bot for HeuristicBot {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if view.legal_actions.is_empty() {
            return None;
        }
        if view.phase == Phase::Play(Zone::Hidden) {
            let i = choose(&mut self.rng, view.legal_actions.len());
            return Some(view.legal_actions[i].clone());
        }
        // Do not repeatedly give the opponent the last ordinary card
        // and then have to pick it up again. Keep a legal finisher if
        // the only remaining zone is this visible hand or face-up row.
        let seat = &view.players[view.seat];
        let last_zone = view.rules == RuleSet::House
            && view.stock_count == 0
            && seat.hidden_count == 0
            && (view.own_hand.is_empty() || seat.open.is_empty());
        let ordinary =
            if last_zone { view.own_hand.iter().chain(&seat.open).filter(|c| view.rules.can_finish_with(c.rank)).count() } else { 0 };
        let best = view
            .legal_actions
            .iter()
            .filter_map(|action| {
                let Action::Play { from, slots } = action else {
                    return None;
                };
                let cards = view.own_row(*from);
                // Slots are in index order, not necessarily in straight order.
                let mut cost = ReserveValue::Withhold;
                let mut ordinary_played = 0;
                for &i in slots {
                    let rank = cards.get(i)?.rank;
                    cost = cost.min(reserve_value(rank));
                    ordinary_played += usize::from(view.rules.can_finish_with(rank));
                }
                if last_zone && ordinary > 0 && ordinary_played == ordinary && slots.len() < cards.len() {
                    cost = ReserveValue::Withhold;
                }
                Some((action, cost, std::cmp::Reverse(slots.len())))
            })
            .min_by_key(|(_, value, length)| (*value, *length))
            .map(|(action, _, _)| (*action).clone());
        best.or_else(|| view.legal_actions.iter().find(|action| **action == Action::Gamble).cloned())
            .or_else(|| view.legal_actions.iter().find(|action| **action == Action::PickUp).cloned())
            .or_else(|| view.legal_actions.iter().find(|action| **action == Action::Pass).cloned())
    }
}

fn subsets(from: VisibleZone, remaining: &[usize], limit: usize, picked: &mut Vec<usize>, actions: &mut Vec<Action>) {
    if picked.len() == limit {
        return;
    }
    for (offset, slot) in remaining.iter().copied().enumerate() {
        picked.push(slot);
        actions.push(Action::Play { from, slots: picked.clone() });
        subsets(from, &remaining[offset + 1..], limit, picked, actions);
        picked.pop();
    }
}

impl Game {
    /// Build the canonical move menu without looking up concealed values.
    pub fn legal_actions(&self) -> Vec<Action> {
        if self.setup || self.is_finished() {
            return Vec::new();
        }
        if self.can_pass() {
            return vec![Action::Pass];
        }
        let p = &self.players[self.turn];
        let (from, cards) = match self.zone() {
            Zone::Hand => (VisibleZone::Hand, &p.hand),
            Zone::Open => (VisibleZone::Open, &p.open),
            Zone::Hidden => return (0..p.hidden.len()).map(|slot| Action::RevealBlind { slot }).collect(),
        };
        let mut by_rank: [Vec<usize>; Rank::COUNT] = std::array::from_fn(|_| Vec::new());
        for (i, card) in cards.iter().enumerate() {
            if self.can_play(i) {
                by_rank[card.rank.index()].push(i);
            }
        }
        let mut actions = Vec::new();
        for (rank, group) in Rank::ALL.into_iter().zip(&by_rank) {
            if group.is_empty() {
                continue;
            }
            // The complete group can be forbidden even though each
            // singleton is legal. Keep every smaller legal subset.
            let limit = if self.finish_allowed(rank, group.len()) { 4 } else { group.len() - 1 };
            subsets(from, group, limit, &mut Vec::with_capacity(4), &mut actions);
        }
        // Canonicalize suit-equivalent runs, not ordinary groups. Use
        // all visible ranks, even those blocked individually after a high
        // pile (a starting two can make them legal in the same play).
        for (low, high) in self.runs() {
            let mut slots: Vec<_> =
                low.through(high).map(|rank| cards.iter().position(|c| c.rank == rank).expect("run rank exists")).collect();
            slots.sort_unstable();
            actions.push(Action::Play { from, slots });
        }
        if self.can_gamble() {
            actions.push(Action::Gamble);
        }
        if self.can_pickup() {
            actions.push(Action::PickUp);
        }
        actions
    }

    /// The acting seat's view. The policy never receives a reference to Game.
    pub fn observation(&self) -> Observation {
        Observation {
            seat: self.turn,
            rules: self.rules(),
            phase: if self.is_finished() {
                Phase::Finished
            } else if self.setup {
                Phase::Setup
            } else {
                Phase::Play(self.zone())
            },
            winner: self.winner,
            own_hand: self.players[self.turn].hand.clone(),
            players: std::array::from_fn(|seat| {
                let p = &self.players[seat];
                PlayerView { open: p.open.clone(), hand_count: p.hand.len(), hidden_count: p.hidden.len() }
            }),
            stock_count: self.stock.len(),
            pile: self.pile.clone(),
            discarded_count: self.discarded_count(),
            history: self.history.iter().cloned().collect(),
            legal_actions: self.legal_actions(),
            card_knowledge: self.card_knowledge(self.turn).expect("a legal turn belongs to a player"),
        }
    }

    /// Apply a typed proposal against the live rules. Rejection never advances
    /// the turn, draws a card or records an event.
    pub fn apply_action(&mut self, action: &Action) -> bool {
        if self.setup || self.is_finished() {
            return false;
        }
        match action {
            Action::Play { from, slots } => {
                let same_zone = matches!((*from, self.zone()), (VisibleZone::Hand, Zone::Hand) | (VisibleZone::Open, Zone::Open));
                same_zone && slots.windows(2).all(|w| w[0] < w[1]) && self.play(slots)
            }
            Action::RevealBlind { slot } => self.zone() == Zone::Hidden && self.play(&[*slot]),
            Action::Gamble => self.gamble(),
            Action::PickUp => self.pickup(),
            Action::Pass => self.pass(),
        }
    }

    /// Synchronously request and validate one choice from a policy. No
    /// fallback is performed if a policy does not supply a legal action.
    pub fn bot_turn_with(&mut self, bot: &mut (impl Bot + ?Sized)) -> Result<Action, BotTurnError> {
        let view = self.observation();
        if view.legal_actions.is_empty() {
            return Err(BotTurnError::NoLegalActions);
        }
        let action = bot.choose(&view).ok_or(BotTurnError::NoDecision)?;
        if self.apply_action(&action) {
            Ok(action)
        } else {
            Err(BotTurnError::IllegalAction(action))
        }
    }

    pub(crate) fn record_public(&mut self, event: PublicEvent) {
        if self.history.len() >= HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.history.push_back(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }
    fn scenario(hand: Vec<Card>, open: Vec<Card>, hidden: Vec<Card>) -> Game {
        let mut game = Game::new(1);
        game.setup = false;
        game.stock.clear();
        game.players[0].hand = hand;
        game.players[0].open = open;
        game.players[0].hidden = hidden;
        game
    }
    fn hand(slots: Vec<usize>) -> Action {
        Action::Play { from: VisibleZone::Hand, slots }
    }
    // Independent copy of the pre-interface decision rule, not a call to
    // the new baseline policy from a second wrapper.
    fn legacy_turn(game: &mut Game) -> bool {
        let p = &game.players[game.turn];
        let source = match game.zone() {
            Zone::Hand => &p.hand,
            Zone::Open => &p.open,
            Zone::Hidden if p.hidden.is_empty() => return false,
            Zone::Hidden => {
                let i = choose(&mut game.rng, p.hidden.len());
                return game.play(&[i]);
            }
        };
        let rank =
            source.iter().enumerate().filter(|(i, _)| game.can_play(*i)).min_by_key(|(_, c)| reserve_value(c.rank)).map(|(_, c)| c.rank);
        if let Some(rank) = rank {
            let slots: Vec<_> = source.iter().enumerate().filter_map(|(i, c)| (c.rank == rank).then_some(i)).collect();
            game.play(&slots)
        } else {
            game.gamble() || game.pickup()
        }
    }

    #[test]
    fn both_bot_seats_receive_the_same_card_knowledge_as_their_human_view() {
        let mut game = Game::new(9);
        let exposed = game.players[0].open[2];
        assert!(game.swap_open(0, 2));
        for seat in 0..2 {
            game.turn = seat;
            let observation = game.observation();
            assert_eq!(observation.card_knowledge, game.card_knowledge(seat).unwrap());
            assert_eq!(observation.card_knowledge.known_opponent_hand, if seat == 1 { vec![exposed] } else { Vec::new() });
        }
    }

    #[test]
    fn same_voluntary_choices_for_both_seats_only_in_house_games() {
        for seat in 0..2 {
            let mut g = scenario(vec![c(7, 0), c(5, 0), c(4, 0)], vec![], vec![]);
            g.players.swap(0, seat);
            g.turn = seat;
            g.pile.push(c(6, 0));
            g.stock.push(c(10, 0));
            assert_eq!(g.observation().legal_actions, [hand(vec![0])]);
            assert!(!g.apply_action(&Action::Gamble) && !g.apply_action(&Action::PickUp));
            g.rules = RuleSet::House;
            let v = g.observation();
            assert_eq!(v.rules, RuleSet::House);
            assert_eq!(v.legal_actions, [hand(vec![0]), Action::Gamble, Action::PickUp]);
            for action in &v.legal_actions {
                assert!(g.clone().apply_action(action));
            }
            assert!(g.apply_action(&Action::Gamble));
            assert_eq!(g.turn, seat); // a voluntary ten still clears and grants another turn
            assert_eq!(g.discarded_count(), 2);
            assert!(g.stock.is_empty() && g.pile.is_empty());
            assert_eq!(g.players[seat].hand, v.own_hand);
            assert!(!g.can_pickup() && !g.can_gamble());
        }
    }

    #[test]
    fn house_bot_keeps_an_ordinary_finisher_when_it_can() {
        let mut game = scenario(vec![c(2, 0), c(5, 0)], vec![], vec![]);
        game.players[1] = crate::Player { hand: vec![c(2, 1)], ..Default::default() };
        game.rules = RuleSet::House;
        assert!(game.bot_turn());
        assert_eq!(game.players[0].hand, [c(5, 0)]);
        assert!(game.bot_turn()); // lone two picks up the other two
        assert!(game.bot_turn());
        assert_eq!(game.winner, Some(0));
    }

    #[test]
    fn canonical_house_runs_are_executable_and_bounded() {
        let deck = (2..=14).flat_map(|r| (0..4).map(move |s| c(r, s))).collect();
        let mut game = scenario(deck, vec![], vec![]);
        game.rules = RuleSet::House;
        let menu = game.legal_actions();
        assert_eq!(menu.len(), 13 * 15 + 24); // 15 sets per rank and 24 intervals
        assert!(menu.contains(&hand(vec![0, 4, 8, 12, 16, 20, 24, 28])));
        for action in &menu {
            assert!(game.clone().apply_action(action));
        }
        assert!(game.apply_action(&hand(vec![1, 6, 11]))); // human suit choice
        assert_eq!(game.last_card, Some(c(4, 3)));
        let mut game = scenario(vec![c(4, 2), c(3, 0), c(2, 1)], vec![], vec![]);
        game.rules = RuleSet::House;
        game.pile = vec![c(14, 2)];
        assert!(game.legal_actions().contains(&hand(vec![0, 1, 2])));
        assert!(game.bot_turn());
        assert_eq!(game.winner, Some(0));
        assert_eq!(game.last_card, Some(c(4, 2)));
    }

    #[test]
    fn house_heuristic_can_gamble_or_pick_up_through_the_shared_menu() {
        for has_stock in [false, true] {
            let mut game = scenario(vec![c(4, 1)], vec![], vec![c(14, 0)]);
            game.rules = RuleSet::House;
            game.pile = vec![c(9, 3)];
            if has_stock {
                game.stock.push(c(12, 0));
            }
            let expected = if has_stock { Action::Gamble } else { Action::PickUp };
            assert!(game.observation().legal_actions.contains(&expected));
            assert_eq!(game.bot_turn_with(&mut HeuristicBot::new(0)), Ok(expected));
            assert_eq!(game.turn, 1);
        }
    }

    #[test]
    fn exact_subsets_including_distinct_same_rank_cards() {
        let game = scenario(vec![c(8, 0), c(8, 1), c(8, 2), c(13, 0), c(2, 0)], vec![], vec![c(3, 0)]);
        let view = game.observation();
        assert_eq!(view.legal_actions.len(), 9);
        assert!(view.legal_actions.contains(&hand(vec![0, 2])));
        assert!(view.legal_actions.contains(&hand(vec![0, 1, 2])));
        assert!(!view.legal_actions.contains(&hand(vec![0, 3])));
        for mask in 1_u32..32 {
            let slots: Vec<_> = (0..5).filter(|i| (mask & (1 << *i)) != 0).collect();
            let proposal = hand(slots);
            assert_eq!(game.clone().apply_action(&proposal), view.legal_actions.contains(&proposal));
        }
    }

    #[test]
    fn ordinary_policy_is_legal_for_both_seats_and_preserves_a_baseline() {
        for seed in 0..48 {
            let mut plain = Game::new(seed);
            plain.start();
            let mut plugin = plain.clone();
            let mut seeded = plain.clone();
            let mut bot = HeuristicBot::new(plain.rng);
            for _ in 0..50_000 {
                let v = plugin.observation();
                assert_eq!(v, plain.observation());
                if v.phase == Phase::Finished {
                    break;
                }
                let choice = plugin.bot_turn_with(&mut bot).expect("bot has a legal action");
                assert!(v.legal_actions.contains(&choice));
                assert!(legacy_turn(&mut plain));
                assert_eq!(seeded.try_bot_turn(), Ok(choice));
                assert_eq!(seeded.observation(), plugin.observation());
                assert_eq!(seeded.rng, bot.rng);
            }
            assert!(plain.winner.is_some());
        }
    }

    #[test]
    fn observations_are_identical_despite_different_concealed_cards_and_rng() {
        let mut a = Game::new(99);
        a.start();
        let mut b = a.clone();
        let other = 1 - b.turn;
        std::mem::swap(&mut b.players[other].hand[0], &mut b.stock[0]);
        std::mem::swap(&mut b.players[b.turn].hidden[0], &mut b.stock[1]);
        std::mem::swap(&mut b.players[other].hidden[0], &mut b.stock[2]);
        b.stock.reverse();
        b.rng ^= 5;
        assert_ne!(a.players[other].hand, b.players[other].hand);
        assert_eq!(a.observation(), b.observation());
        for game in [&mut a, &mut b] {
            game.forced_lead = None;
            game.players[game.turn].hand.clear();
            game.players[game.turn].open.clear();
        }
        let v = a.observation();
        assert_eq!(v, b.observation());
        assert_eq!(v.legal_actions, (0..3).map(|slot| Action::RevealBlind { slot }).collect::<Vec<_>>());
    }

    #[test]
    fn public_actions_and_reveals_are_recorded_in_order_without_secret_draw() {
        let mut game = scenario(vec![c(10, 0)], vec![], vec![c(3, 0)]);
        game.pile = vec![c(13, 0)];
        game.stock = vec![c(4, 0), c(5, 0), c(6, 0)];
        assert!(game.apply_action(&hand(vec![0])));
        assert_eq!(
            game.history.iter().cloned().collect::<Vec<_>>(),
            vec![
                PublicEvent::Played { seat: 0, from: VisibleZone::Hand, cards: vec![c(10, 0)] },
                PublicEvent::Cleared { seat: 0, reason: ClearReason::Ten, count: 2 },
            ]
        );
        assert_eq!(game.players[0].hand.len(), 3); // Refill happened; no card names in history.
        game.players[0].hand.clear();
        game.pile = vec![c(14, 0)];
        assert!(game.apply_action(&Action::RevealBlind { slot: 0 }));
        assert_eq!(
            game.history.get(2),
            Some(&PublicEvent::Revealed { seat: 0, from: RevealSource::Blind, card: c(3, 0), accepted: false })
        );
        assert_eq!(game.history.get(3), Some(&PublicEvent::PickedUp { seat: 0, cards: vec![c(14, 0), c(3, 0)] }));
    }

    #[test]
    fn history_bound_and_stock_gamble_are_exact() {
        let mut game = scenario(vec![c(3, 0)], vec![], vec![c(4, 0)]);
        game.pile = vec![c(14, 0)];
        game.stock.push(c(5, 0));
        assert_eq!(game.legal_actions(), vec![Action::Gamble, Action::PickUp]);
        assert!(game.apply_action(&Action::Gamble));
        assert_eq!(
            game.history.front(),
            Some(&PublicEvent::Revealed { seat: 0, from: RevealSource::Stock, card: c(5, 0), accepted: false })
        );
        for count in 0..70 {
            game.record_public(PublicEvent::Cleared { seat: 0, reason: ClearReason::FourOfAKind, count });
        }
        let history = game.observation().history;
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history.first(), Some(&PublicEvent::Cleared { seat: 0, reason: ClearReason::FourOfAKind, count: 6 }));
    }

    #[test]
    fn fabricated_and_missing_proposals_do_not_change_state() {
        struct Fixed(Option<Action>);
        impl Bot for Fixed {
            fn choose(&mut self, _: &Observation) -> Option<Action> {
                self.0.clone()
            }
        }
        let mut game = scenario(vec![c(4, 0), c(5, 0)], vec![], vec![c(7, 0)]);
        game.stock.push(c(6, 0));
        game.pile.push(c(3, 0));
        let before = format!("{game:?}");
        for invalid in [
            hand(vec![]),
            hand(vec![99]),
            hand(vec![0, 0]),
            hand(vec![0, 1]),
            Action::Play { from: VisibleZone::Open, slots: vec![0] },
            Action::RevealBlind { slot: 0 },
            Action::Gamble,
            Action::PickUp,
        ] {
            let result = game.bot_turn_with(&mut Fixed(Some(invalid.clone())));
            assert_eq!(result, Err(BotTurnError::IllegalAction(invalid)));
            assert_eq!(format!("{game:?}"), before);
        }
        assert_eq!(game.bot_turn_with(&mut Fixed(None)), Err(BotTurnError::NoDecision));
        assert_eq!(format!("{game:?}"), before);
    }
}
