//! Proof-only late House search with a small public uncertainty set.
//! L2 remains unchanged; this extension only sees stock-empty positions
//! with a surviving face-down card and at most three unlocated cards.
use super::{Action, Observation, Phase, VisibleZone};
#[cfg(target_arch = "wasm32")]
use crate::web_clock::Instant;
use crate::{Card, DealSize, Game, Player, Rank, RuleSet};
use std::collections::BTreeMap;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const MAX_UNKNOWN: usize = 3;
const MAX_DEPTH: usize = 5;
const MAX_NODES: usize = 384;
const WATCHDOG: Duration = Duration::from_secs(1);

/// Returns a proven move (if different from the incumbent) and whether a
/// wall-clock cutoff fired. The fixed node cap is the normal work limit.
pub fn reserves_measured(view: &Observation, fallback: &Action) -> (Option<Action>, bool) {
    let mut budget = Budget { start: Instant::now(), left: MAX_NODES, watchdog: false };
    let choice = choose(view, fallback, &mut budget);
    (choice, budget.watchdog)
}

fn choose(view: &Observation, fallback: &Action, budget: &mut Budget) -> Option<Action> {
    if view.legal_actions.len() < 2 {
        return None;
    }
    let preferred = view.legal_actions.iter().position(|a| a == fallback)?;
    let worlds = public_worlds(view)?;
    let mut actions = view.legal_actions.clone();
    actions.swap(0, preferred);

    // Every proof must work in EVERY compatible world, and after each
    // action our policy may branch only on actual public observations.
    if finishes(&worlds[0], &actions[0]) {
        return None;
    }
    if let Some(win) = actions.iter().find(|action| finishes(&worlds[0], action)) {
        return Some(win.clone());
    }
    for depth in 2..=MAX_DEPTH {
        for action in &actions {
            let children = worlds.iter().map(|world| budget.child(world, action)).collect::<Result<Vec<_>, _>>().ok()?;
            if children_win(children, view.seat, depth - 1, budget).ok()? {
                return (action != fallback).then(|| action.clone());
            }
        }
    }
    None
}

// Only the positions of these few unlocated identities vary. Everything
// else is copied from public zones, our hand or explicitly known members
// of their hand. A stock-empty House game supplies no rank exclusions
// from forced pickups, so considering all permutations is conservative.
fn public_worlds(view: &Observation) -> Option<Vec<Game>> {
    let k = &view.card_knowledge;
    if view.rules != RuleSet::House
        || !matches!(view.phase, Phase::Play(_))
        || view.winner.is_some()
        || view.seat > 1
        || view.stock_count != 0
        || k.stock_count != 0
        || k.hidden_count != view.players.each_ref().map(|p| p.hidden_count)
        || k.hidden_count == [0, 0]
        || k.unknown.is_empty()
        || k.unknown.len() > MAX_UNKNOWN
        || k.unknown.len() != k.unknown_opponent_hand + k.hidden_count.iter().sum::<usize>()
        || view.own_hand.len() != view.players[view.seat].hand_count
        || k.known_opponent_hand.len() + k.unknown_opponent_hand != view.players[1 - view.seat].hand_count
        || k.cleared.len() != view.discarded_count
        || k.pile != view.pile
    {
        return None;
    }
    let mut mask = 0u64;
    for card in view
        .own_hand
        .iter()
        .chain(&k.known_opponent_hand)
        .chain(&k.unknown)
        .chain(view.players.iter().flat_map(|p| &p.open))
        .chain(&view.pile)
        .chain(&k.cleared)
    {
        let bit = 1u64 << card.deck_index();
        if mask & bit != 0 {
            return None;
        }
        mask |= bit;
    }
    if mask.count_ones() as usize != Card::DECK_SIZE {
        return None;
    }

    let mut worlds = Vec::new();
    permutations(&mut k.unknown.clone(), 0, &mut |cards| {
        let (hand, tail) = cards.split_at(k.unknown_opponent_hand);
        let (left, right) = tail.split_at(k.hidden_count[0]);
        let mut players = [Player::default(), Player::default()];
        for (seat, hidden) in [left, right].into_iter().enumerate() {
            players[seat].open = view.players[seat].open.clone();
            players[seat].hidden = hidden.to_vec();
        }
        players[view.seat].hand = view.own_hand.clone();
        let other = &mut players[1 - view.seat].hand;
        other.clone_from(&k.known_opponent_hand);
        other.extend_from_slice(hand);

        worlds.push(Game {
            players,
            stock: Vec::new(),
            pile: view.pile.clone(),
            turn: view.seat,
            winner: None,
            setup: false,
            last_card: None,
            rules: RuleSet::House,
            deal_size: DealSize::STANDARD,
            discarded: k.cleared.clone(),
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
        });
    });
    // Exact root slot order is preserved for our own hand and both
    // public rows. In a real deal that has exhausted stock after 3/4-card
    // setup, the compulsory opening lead has already been resolved.
    worlds.iter().all(|world| world.legal_actions() == view.legal_actions).then_some(worlds)
}

fn permutations<F: FnMut(&[Card])>(cards: &mut [Card], at: usize, emit: &mut F) {
    if at == cards.len() {
        emit(cards);
        return;
    }
    for i in at..cards.len() {
        // Suits never matter to the game rules or the public rank
        // projection. Equal ranks cannot add another slot hypothesis.
        if (at..i).any(|j| cards[j].rank == cards[i].rank) {
            continue;
        }
        cards.swap(at, i);
        permutations(cards, at + 1, emit);
        cards.swap(at, i);
    }
}

struct Budget {
    start: Instant,
    left: usize,
    watchdog: bool,
}

#[derive(Debug)]
struct Cutoff;

impl Budget {
    fn child(&mut self, world: &Game, action: &Action) -> Result<Game, Cutoff> {
        if self.left == 0 {
            return Err(Cutoff);
        }
        if !crate::hard_bot::search::incumbent_has_time() {
            self.watchdog = true;
            return Err(Cutoff);
        }
        if self.start.elapsed() >= WATCHDOG {
            self.watchdog = true;
            return Err(Cutoff);
        }
        self.left -= 1;
        let mut child = world.clone();
        if !child.apply_action(action) {
            return Err(Cutoff);
        }
        child.history.clear();
        Ok(child)
    }
}

/// Projection onto only facts the observer can actually see after each
/// hypothetical action. Coarsening suits, exact opponent hand memory and
/// public event history can merge distinguishable worlds but cannot let
/// our future play branch on a concealed card. Slots of our currently
/// visible hand/row refer to identical rank sequences within each group.
#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Visible {
    actor: usize,
    winner: Option<usize>,
    draw: bool,
    hand: Vec<Rank>,
    others_hand_size: usize,
    hidden_sizes: [usize; 2],
    opens: [Vec<Rank>; 2],
    pile: Vec<Rank>,
    cleared: Vec<Rank>,
}

impl Visible {
    fn after(game: &Game, seat: usize) -> Self {
        let ranks = |zone: &[Card]| zone.iter().map(|c| c.rank).collect();
        Self {
            actor: game.turn,
            winner: game.winner,
            draw: game.is_draw(),
            hand: ranks(&game.players[seat].hand),
            others_hand_size: game.players[1 - seat].hand.len(),
            hidden_sizes: game.players.each_ref().map(|p| p.hidden.len()),
            opens: game.players.each_ref().map(|p| ranks(&p.open)),
            pile: ranks(&game.pile),
            cleared: ranks(&game.discarded),
        }
    }
}

fn finishes(game: &Game, action: &Action) -> bool {
    let p = &game.players[game.turn];
    if p.hidden.is_empty() {
        let (from, n) = if p.hand.is_empty() {
            (VisibleZone::Open, p.open.len())
        } else if p.open.is_empty() {
            (VisibleZone::Hand, p.hand.len())
        } else {
            return false;
        };
        matches!(action, Action::Play { from: z, slots } if *z == from && slots.len() == n)
    } else {
        false
    }
}

fn children_win(children: Vec<Game>, seat: usize, depth: usize, budget: &mut Budget) -> Result<bool, Cutoff> {
    let mut groups = BTreeMap::<Visible, Vec<Game>>::new();
    for world in children {
        groups.entry(Visible::after(&world, seat)).or_default().push(world);
    }
    for worlds in groups.values() {
        if !force_win(worlds, seat, depth, budget)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn force_win(worlds: &[Game], seat: usize, depth: usize, budget: &mut Budget) -> Result<bool, Cutoff> {
    let root = &worlds[0];
    if let Some(winner) = root.winner {
        return Ok(winner == seat);
    }
    if depth == 0 || root.is_draw() {
        return Ok(false);
    }

    if root.turn == seat {
        // The entire legal menu depends only on the observer's visible
        // ranks, public pile and reserve counts. No action may depend
        // on which world happened to supply its hidden card assignment.
        for action in root.legal_actions() {
            if finishes(root, &action) {
                return Ok(true);
            }
            let children = worlds.iter().map(|world| budget.child(world, &action)).collect::<Result<Vec<_>, _>>()?;
            if children_win(children, seat, depth - 1, budget)? {
                return Ok(true);
            }
        }
        Ok(false)
    } else {
        if depth == 1 {
            return Ok(false);
        }
        // Give the adversary any legal reply in every world. Branch
        // only if distinct public evidence lets US tell replies apart.
        let mut children = Vec::new();
        for world in worlds {
            for action in world.legal_actions() {
                if finishes(world, &action) {
                    return Ok(false);
                }
                children.push(budget.child(world, &action)?);
            }
        }
        if children.is_empty() {
            return Ok(false);
        }
        children_win(children, seat, depth - 1, budget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::{Bot, HeuristicBot};

    fn position(mine: &[u8], theirs: &[u8], open: &[u8], concealed: &[u8]) -> Game {
        let mut g = Game::with_rules(1, RuleSet::House, DealSize::STANDARD);
        g.setup = false;
        g.turn = 0;
        g.players = [Player::default(), Player::default()];
        g.stock.clear();
        g.discarded = Card::deck().collect();
        let mut take = |ranks: &[u8]| -> Vec<Card> {
            ranks
                .iter()
                .map(|rank| {
                    let i = g.discarded.iter().position(|card| u8::from(card.rank) == *rank).unwrap();
                    g.discarded.remove(i)
                })
                .collect()
        };
        g.players[0].hand = take(mine);
        g.players[1].hand = take(theirs);
        g.players[1].open = take(open);
        g.players[1].hidden = take(concealed);
        g
    }

    fn seed_pile(game: &mut Game, rank: Rank) {
        let i = game.discarded.iter().position(|c| c.rank == rank).unwrap();
        game.pile.push(game.discarded.remove(i));
    }

    fn hand(slot: usize) -> Action {
        Action::Play { from: VisibleZone::Hand, slots: vec![slot] }
    }

    #[test]
    fn stronger_card_blocks_both_hidden_reveals() {
        let mut g = position(&[3, 8], &[], &[], &[5, 7]);
        seed_pile(&mut g, Rank::Four);
        let view = g.observation();
        assert_eq!(public_worlds(&view).unwrap().len(), 2);
        assert_eq!(reserves_measured(&view, &Action::PickUp), (Some(hand(1)), false));
        g.players[1].hidden.swap(0, 1);
        assert_eq!(g.observation(), view);
        assert_eq!(reserves_measured(&g.observation(), &Action::PickUp), (Some(hand(1)), false));
    }

    #[test]
    fn all_worlds_include_public_open_cards_and_legal_opponent_choices() {
        let mut g = position(&[3, 8], &[], &[6, 6], &[5, 6, 7]);
        seed_pile(&mut g, Rank::Four);
        assert_eq!(reserves_measured(&g.observation(), &Action::PickUp).0, Some(hand(1)));
        let mut g = position(&[3, 8], &[], &[], &[5, 9]);
        seed_pile(&mut g, Rank::Four);
        assert_ne!(reserves_measured(&g.observation(), &Action::PickUp).0, Some(hand(1)));
    }

    #[test]
    fn common_policy_does_not_choose_a_blind_slot_with_hindsight() {
        let mut a = position(&[8], &[5], &[], &[3, 9]);
        a.pile = std::mem::take(&mut a.players[0].hand);
        a.players[0].hidden = std::mem::take(&mut a.players[1].hidden);
        let mut b = a.clone();
        b.players[0].hidden.swap(0, 1);
        assert!(Visible::after(&a, 0) == Visible::after(&b, 0));
        let check = |worlds: &[Game]| {
            let mut budget = Budget { start: Instant::now(), left: 128, watchdog: false };
            force_win(worlds, 0, 3, &mut budget).unwrap()
        };
        assert!(check(std::slice::from_ref(&a)));
        assert!(check(std::slice::from_ref(&b)));
        assert!(!check(&[a, b]));
    }

    #[test]
    fn exposed_minirun_never_changes_an_illegal_action() {
        let mut heuristic = HeuristicBot::new(0);
        let (mut considers, mut changes) = (0, 0);
        for size in [3, 4] {
            for deal in 0..24 {
                let mut g = Game::with_rules(deal, RuleSet::House, DealSize::new(size).unwrap());
                g.start();
                for _ in 0..512 {
                    if g.is_finished() {
                        break;
                    }
                    let v = g.observation();
                    let a = heuristic.choose(&v).unwrap();
                    considers += usize::from(v.legal_actions.len() >= 2 && public_worlds(&v).is_some());
                    let (change, watchdog) = reserves_measured(&v, &a);
                    assert!(!watchdog);
                    changes += usize::from(change.is_some());
                    let chosen = change.unwrap_or(a);
                    assert!(v.legal_actions.contains(&chosen));
                    assert!(g.apply_action(&chosen));
                }
            }
        }
        assert!(considers > 0);
        eprintln!("48 public development games: {considers} eligible decisions, {changes} proven changes");
    }
}
