//! Private House adjudication. Policies see the outcome, never the positions.
use super::{Card, Game, Rank, RuleSet};
use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Default)]
pub(super) struct Repetitions {
    counts: HashMap<Position, u8>,
    drawn: bool,
}

impl Repetitions {
    pub(super) fn is_draw(&self) -> bool {
        self.drawn
    }
}

// Do not add a transcript of concealed cards to diagnostics.
impl fmt::Debug for Repetitions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Repetitions")
            .field("drawn", &self.drawn)
            .finish_non_exhaustive()
    }
}

// HashMap compares the full key, not just its hash. With an empty stock,
// every card outside these live zones has been discarded; discard order,
// policy memory, private RNG and presentation history do not affect legality.
#[derive(Clone, Eq, Hash, PartialEq)]
struct Position {
    turn: usize,
    forced_lead: Option<Rank>,
    hands: [u64; 2],
    open: [Vec<Card>; 2],
    hidden: [Vec<Card>; 2],
    pile: Vec<Card>,
}

impl Position {
    fn of(game: &Game) -> Self {
        // One bit per physical card in the unique 52-card deck. A pickup
        // can reorder a hand without changing which cards the seat holds.
        let hands = game.players.each_ref().map(|p| {
            p.hand.iter().fold(0u64, |set, c| {
                set | (1 << (c.suit.index() * Rank::COUNT + c.rank.index()))
            })
        });
        Self {
            turn: game.turn,
            forced_lead: game.forced_lead,
            hands,
            open: game.players.each_ref().map(|p| p.open.clone()),
            hidden: game.players.each_ref().map(|p| p.hidden.clone()),
            pile: game.pile.clone(),
        }
    }
}

impl Game {
    /// Once per settled decision boundary, including the action that
    /// exhausts the stock. Reveals resolve as a play OR a pickup, not both.
    pub(super) fn record_endgame_position(&mut self) {
        if self.rules != RuleSet::House
            || self.setup
            || !self.stock.is_empty()
            || self.is_finished()
        {
            return;
        }
        let position = Position::of(self);
        let visits = self.repetitions.counts.entry(position).or_default();
        *visits += 1;
        self.repetitions.drawn = *visits == 3;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bot::{Action, Phase, VisibleZone},
        DealSize, DrawReason, Player, Suit,
    };

    fn card(rank: u8) -> Card {
        Card::try_from((rank, 0)).unwrap()
    }

    // One card left to gamble on a nine. Leave a complete, unique deck.
    fn endgame() -> Game {
        let mut game = Game::with_rules(1, RuleSet::House, DealSize::new(2).unwrap());
        game.setup = false;
        game.turn = 1;
        game.stock = vec![card(8)];
        game.pile = vec![card(9)];
        game.players = [
            Player {
                hand: vec![card(3), card(4)],
                open: vec![card(11), card(12)],
                hidden: vec![card(13), card(14)],
            },
            Player {
                hand: vec![card(7), card(5)],
                open: vec![card(2), card(6)],
                hidden: vec![card(10), Card::new(Rank::Three, Suit::Hearts)],
            },
        ];
        game.discarded = Card::deck()
            .filter(|c| {
                !game.stock.contains(c)
                    && !game.pile.contains(c)
                    && game.players.iter().all(|p| {
                        !p.hand.contains(c) && !p.open.contains(c) && !p.hidden.contains(c)
                    })
            })
            .collect();
        game
    }

    fn visits(game: &Game) -> u8 {
        game.repetitions
            .counts
            .get(&Position::of(game))
            .copied()
            .unwrap_or(0)
    }

    #[test]
    fn third_position_ends_a_legal_cycle_despite_hand_reordering_and_new_history() {
        let mut g = endgame();
        assert!(g.apply_action(&Action::Gamble)); // eight fails, pickup exhausts the stock
        assert!(g.stock.is_empty() && g.pile.is_empty());
        assert_eq!(visits(&g), 1);
        let original = g.players[0].hand.clone();
        let cycle = |g: &mut Game| {
            // A:3 B:7 A:takes; B:5 A:7 B:takes. Both hands return in a new order.
            for rank in [3, 7, 0, 5, 7, 0] {
                assert!(!g.is_finished());
                let action = if rank == 0 {
                    Action::PickUp
                } else {
                    let slot = g.players[g.turn]
                        .hand
                        .iter()
                        .position(|c| *c == card(rank))
                        .unwrap();
                    Action::Play {
                        from: VisibleZone::Hand,
                        slots: vec![slot],
                    }
                };
                assert!(g.observation().legal_actions.contains(&action));
                assert!(g.apply_action(&action));
            }
        };
        cycle(&mut g);
        assert_ne!(g.players[0].hand, original);
        assert_eq!(visits(&g), 2);
        // Rejected actions and speculative playouts cannot advance the live clock.
        let mut copy = g.clone();
        cycle(&mut copy);
        assert_eq!(copy.draw_reason(), Some(DrawReason::ThreefoldRepetition));
        for _ in 0..5 {
            assert!(!g.pickup() && !g.play(&[]) && !g.is_finished());
            assert_ne!(g.observation().phase, Phase::Finished);
        }
        assert_eq!(visits(&g), 2);
        cycle(&mut g);
        assert_eq!(visits(&g), 3);
        assert_eq!(g.draw_reason(), Some(DrawReason::ThreefoldRepetition));
        assert!(g.is_draw() && g.is_finished() && g.winner.is_none());
        assert_eq!(g.observation().phase, Phase::Finished);
        assert!(g.legal_actions().is_empty() && !g.bot_turn() && !g.play(&[0]));
    }

    #[test]
    fn seeded_headless_games_draw_on_both_a_play_and_a_pickup() {
        for (size, seed, actions) in [(3, 43, 104), (4, 10, 64)] {
            let mut g = Game::with_rules(seed, RuleSet::House, DealSize::new(size).unwrap());
            g.start();
            for _ in 0..actions {
                assert!(!g.is_finished());
                assert!(g.bot_turn());
            }
            assert_eq!(g.draw_reason(), Some(DrawReason::ThreefoldRepetition));
            assert_eq!(visits(&g), 3);
            assert!(g.stock.is_empty() && g.winner.is_none() && !g.bot_turn());
        }
    }

    #[test]
    fn position_includes_seats_restrictions_physical_cards_and_ordered_zones() {
        let mut g = endgame();
        g.pile.push(g.stock.pop().unwrap());
        g.pile.push(g.discarded.pop().unwrap());
        let original = Position::of(&g);
        let different = |change: fn(&mut Game)| {
            let mut other = g.clone();
            change(&mut other);
            assert!(Position::of(&other) != original);
        };
        different(|g| g.turn ^= 1);
        different(|g| g.forced_lead = Some(Rank::Three));
        different(|g| g.pile.swap(0, 1)); // same top card
        different(|g| g.players[0].open.reverse());
        different(|g| g.players[1].hidden.reverse());
        different(|g| g.players[1].hand[0].suit = Suit::Hearts);
        different(|g| g.players[0].hand[0].rank = Rank::Eight);
        different(|g| g.players.swap(0, 1));
        g.players[1].hand.reverse();
        g.last_card = Some(card(4));
        g.rng ^= 1;
        g.discarded.reverse();
        assert!(Position::of(&g) == original);
    }

    #[test]
    fn no_visits_in_setup_standard_or_while_stock_remains() {
        let mut g = endgame();
        for _ in 0..3 {
            g.record_endgame_position();
        }
        assert!(g.repetitions.counts.is_empty());
        g.pile.push(g.stock.pop().unwrap());
        g.setup = true;
        for _ in 0..3 {
            g.record_endgame_position();
        }
        assert!(g.repetitions.counts.is_empty());
        g.discarded.append(&mut g.pile);
        let mut standard = g.clone();
        standard.rules = RuleSet::Standard;
        standard.start();
        for _ in 0..3 {
            standard.record_endgame_position();
        }
        assert!(!standard.is_finished() && standard.repetitions.counts.is_empty());
        g.start();
        g.start();
        assert_eq!(visits(&g), 1);
        assert_eq!(g.forced_lead, Some(Rank::Three));
        assert!(g.play(&[0]));
        assert_eq!(visits(&g), 1);
        assert_eq!(g.forced_lead, None);
    }

    #[test]
    fn pass_counts_once_and_a_winner_is_not_a_draw() {
        let mut g = Game::with_rules(0, RuleSet::House, DealSize::STANDARD);
        g.setup = false;
        g.stock.clear();
        g.players[0] = Player {
            hand: vec![card(2)],
            ..Player::default()
        };
        g.players[1] = Player {
            hand: vec![card(3)],
            ..Player::default()
        };
        assert!(g.pass());
        assert_eq!(visits(&g), 1);
        assert!(g.play(&[0]));
        assert_eq!(g.winner, Some(1));
        assert_eq!(g.draw_reason(), None);
        assert_eq!(visits(&g), 0);
    }

    #[test]
    fn private_counts_do_not_change_either_seats_information() {
        let mut a = endgame();
        let mut b = a.clone();
        b.players[0].hidden.reverse();
        for game in [&mut a, &mut b] {
            assert!(game.gamble());
            assert_eq!(visits(game), 1);
            assert!(game.play(&[0]));
        }
        assert_eq!(a.observation(), b.observation());
        for seat in 0..2 {
            assert_eq!(a.card_knowledge(seat), b.card_knowledge(seat));
        }
    }
}
