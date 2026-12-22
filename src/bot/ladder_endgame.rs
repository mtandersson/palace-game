//! A proof-only House endgame override. Sees exactly what a human can count.
//! The ladder runner supplies the incumbent's choice as the fallback.
use super::{Action, Observation, Phase, VisibleZone};
#[cfg(target_arch = "wasm32")]
use crate::web_clock::Instant;
use crate::{Card, DealSize, Game, Player, RuleSet, Zone};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const MAX_PLIES: usize = 6;
const MAX_NODES: usize = 384;
const SAFETY_BUDGET: Duration = Duration::from_secs(1);

/// Only replace an incumbent decision with a move admitting a forced
/// winning continuation against every legal reply. Later recomputation is
/// independent, so this is not a promise to execute the rest of the line.
#[cfg(test)]
pub fn endgame_override(view: &Observation, fallback: &Action) -> Option<Action> {
    endgame_measured(view, fallback).0
}

pub(crate) fn endgame_measured(view: &Observation, fallback: &Action) -> (Option<Action>, bool) {
    let mut budget = Budget { remaining: MAX_NODES, start: Instant::now(), watchdog: false };
    let choice = solve(view, fallback, &mut budget);
    (choice, budget.watchdog)
}

fn solve(view: &Observation, fallback: &Action, budget: &mut Budget) -> Option<Action> {
    if view.legal_actions.len() < 2 {
        return None;
    }
    let root = public_position(view)?;
    let mut moves = view.legal_actions.clone();
    let preferred = moves.iter().position(|a| a == fallback)?;
    moves.swap(0, preferred);

    // Every visible legal play shedding the entire hand wins: no other
    // zones or stock remain, and the engine filters forbidden finishes.
    if let Some(win) = finish(&root, &moves) {
        return (win != fallback).then(|| win.clone());
    }
    for depth in 2..=MAX_PLIES {
        for action in &moves {
            let child = budget.child(&root, action).ok()?;
            if forced(&child, view.seat, depth - 1, budget).ok()? {
                return (action != fallback).then(|| action.clone());
            }
        }
    }
    None
}

// Rebuild a sandbox solely from a complete public partition of the deck.
// No live Game, stock seed, inferred hand order or hidden slot identity
// crosses the policy boundary. With no stock, deal size has no effect.
// In a real deal, both open and hidden rows are gone only after the opener.
fn public_position(view: &Observation) -> Option<Game> {
    let knowledge = &view.card_knowledge;
    if view.rules != RuleSet::House
        || view.phase != Phase::Play(Zone::Hand)
        || view.winner.is_some()
        || view.stock_count != 0
        || view.seat > 1
        || view.players.iter().any(|p| p.hand_count == 0 || p.hidden_count > 0 || !p.open.is_empty())
        || view.players[view.seat].hand_count != view.own_hand.len()
        || view.players[1 - view.seat].hand_count != knowledge.known_opponent_hand.len()
        || knowledge.stock_count != 0
        || knowledge.hidden_count != [0, 0]
        || knowledge.unknown_opponent_hand != 0
        || !knowledge.unknown.is_empty()
        || knowledge.cleared.len() != view.discarded_count
        || knowledge.pile != view.pile
    {
        return None;
    }
    let mut seen = 0u64;
    for c in view.own_hand.iter().chain(&knowledge.known_opponent_hand).chain(&view.pile).chain(&knowledge.cleared) {
        let bit = 1u64 << c.deck_index();
        if seen & bit != 0 {
            return None;
        }
        seen |= bit;
    }
    if seen.count_ones() as usize != Card::DECK_SIZE {
        return None;
    }

    let mut players = [Player::default(), Player::default()];
    players[view.seat].hand = view.own_hand.clone();
    players[1 - view.seat].hand = knowledge.known_opponent_hand.clone();
    let root = Game {
        players,
        stock: Vec::new(),
        pile: view.pile.clone(),
        turn: view.seat,
        winner: None,
        setup: false,
        last_card: None,
        rules: RuleSet::House,
        deal_size: DealSize::STANDARD,
        discarded: knowledge.cleared.clone(),
        memory: Default::default(),
        setup_stacked: false,
        empty_slots: 0,
        setup_extras: Vec::new(),
        observer_setup: None,
        rng: 0,
        forced_lead: None,
        stock_relead: false,
        history: Default::default(),
        repetitions: Default::default(),
    };
    (root.legal_actions() == view.legal_actions).then_some(root)
}

fn finish<'a>(game: &Game, menu: &'a [Action]) -> Option<&'a Action> {
    let n = game.players[game.turn].hand.len();
    menu.iter().find(|action| matches!(action, Action::Play { from: VisibleZone::Hand, slots } if slots.len() == n))
}

struct Budget {
    remaining: usize,
    start: Instant,
    watchdog: bool,
}

#[derive(Debug)]
struct Cutoff;

impl Budget {
    fn child(&mut self, parent: &Game, action: &Action) -> Result<Game, Cutoff> {
        if self.remaining == 0 {
            return Err(Cutoff);
        }
        if !crate::hard_bot::search::incumbent_has_time() {
            self.watchdog = true;
            return Err(Cutoff);
        }
        if self.start.elapsed() >= SAFETY_BUDGET {
            self.watchdog = true;
            return Err(Cutoff);
        }
        self.remaining -= 1;
        let mut child = parent.clone();
        if !child.apply_action(action) {
            return Err(Cutoff);
        }
        // Events do not affect legal continuations. Avoid recursively
        // cloning projected logs on subsequent hypothetical transitions.
        child.history.clear();
        Ok(child)
    }
}

/// Boolean minimax with short-circuit bounds (OR for our turn, AND for
/// theirs). A clear retains the actor, so never negate values by ply.
/// Cycles that reach the horizon are unresolved, not winning lines.
fn forced(game: &Game, seat: usize, depth: usize, budget: &mut Budget) -> Result<bool, Cutoff> {
    if let Some(winner) = game.winner {
        return Ok(winner == seat);
    }
    let attacking = game.turn == seat;
    if depth == 0 || (depth == 1 && !attacking) || game.is_draw() {
        return Ok(false);
    }
    let actions = game.legal_actions();
    if actions.is_empty() {
        return Ok(false);
    }
    if finish(game, &actions).is_some() {
        return Ok(attacking);
    }
    if depth == 1 {
        return Ok(false);
    }
    for action in &actions {
        let child = budget.child(game, action)?;
        if forced(&child, seat, depth - 1, budget)? == attacking {
            return Ok(attacking);
        }
    }
    Ok(!attacking)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::{Bot, HeuristicBot};

    fn position(mine: &[u8], theirs: &[u8], pile: &[u8]) -> Game {
        let mut game = Game::with_rules(1, RuleSet::House, DealSize::STANDARD);
        game.setup = false;
        game.players = [Player::default(), Player::default()];
        game.stock.clear();
        game.discarded = Card::deck().collect();
        let mut take = |ranks: &[u8]| -> Vec<Card> {
            ranks
                .iter()
                .map(|rank| {
                    let i = game.discarded.iter().position(|c| u8::from(c.rank) == *rank).unwrap();
                    game.discarded.remove(i)
                })
                .collect()
        };
        game.players[0].hand = take(mine);
        game.players[1].hand = take(theirs);
        game.pile = take(pile);
        game
    }

    fn hand(slot: usize) -> Action {
        Action::Play { from: VisibleZone::Hand, slots: vec![slot] }
    }

    #[test]
    fn ten_retains_the_move_and_leaves_a_legal_finish() {
        let mut g = position(&[3, 10], &[5], &[]);
        let a = endgame_override(&g.observation(), &hand(0)).unwrap();
        assert_eq!(a, hand(1));
        assert!(g.apply_action(&a));
        assert_eq!(g.turn, 0);
        assert!(g.apply_action(&hand(0)));
        assert_eq!(g.winner, Some(0));
    }

    #[test]
    fn pressure_forces_pickup_then_low_card_wins() {
        let mut g = position(&[3, 8], &[5], &[]);
        let a = endgame_override(&g.observation(), &hand(0)).unwrap();
        assert_eq!(a, hand(1));
        assert!(g.apply_action(&a));
        assert_eq!(g.legal_actions(), vec![Action::PickUp]);
        assert!(g.apply_action(&Action::PickUp));
        assert!(g.apply_action(&hand(0)));
        assert_eq!(g.winner, Some(0));
    }

    #[test]
    fn no_hidden_state_no_unproved_choices() {
        let mut g = position(&[3, 8], &[5, 6], &[]);
        let card = g.players[1].hand.pop().unwrap();
        g.players[1].hidden.push(card);
        assert!(endgame_override(&g.observation(), &hand(0)).is_none());
        g.players[1].hidden.clear();
        g.players[1].hand.push(card);
        let mut v = g.observation();
        v.card_knowledge.known_opponent_hand.clear();
        assert!(public_position(&v).is_none());
        let mut b = Budget { remaining: 0, start: Instant::now(), watchdog: false };
        assert!(forced(&g, 0, 4, &mut b).is_err());
    }

    #[test]
    fn actual_deals_only_return_legal_replacements() {
        let mut bot = HeuristicBot::new(17);
        for size in [3, 4] {
            for seed in 0..8 {
                let mut g = Game::with_rules(seed, RuleSet::House, DealSize::new(size).unwrap());
                g.start();
                for _ in 0..512 {
                    if g.is_finished() {
                        break;
                    }
                    let v = g.observation();
                    let a = bot.choose(&v).unwrap();
                    let chosen = endgame_override(&v, &a).unwrap_or(a);
                    assert!(v.legal_actions.contains(&chosen));
                    assert!(g.apply_action(&chosen));
                }
            }
        }
    }
}
