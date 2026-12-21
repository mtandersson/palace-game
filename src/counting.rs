//! Perfect memory of public card movements, not access to concealed cards.
use crate::{Card, Game, Rank, Suit, Zone};

const ALL_RANKS: u16 = (1 << Rank::COUNT) - 1;

fn rank_bit(rank: Rank) -> u16 {
    1 << rank.index()
}

/// Keep exact identities only when a public card enters an identifiable hand.
/// Also remember ranks ruled out by a forced pickup or blind stock draw.
/// A subsequent unseen refill resets the restriction conservatively.
#[derive(Clone, Debug)]
pub(crate) struct PublicMemory {
    picked_up: [Vec<Card>; 2],
    allowed: [u16; 2],
}

impl Default for PublicMemory {
    fn default() -> Self {
        Self { picked_up: [Vec::new(), Vec::new()], allowed: [ALL_RANKS; 2] }
    }
}

impl PublicMemory {
    pub(crate) fn played(&mut self, seat: usize, cards: &[Card]) {
        self.picked_up[seat].retain(|card| !cards.contains(card));
    }

    pub(crate) fn picked_up(&mut self, seat: usize, cards: &[Card]) {
        self.picked_up[seat].extend_from_slice(cards);
    }

    pub(crate) fn restrict(&mut self, seat: usize, ranks: u16) {
        self.allowed[seat] &= ranks;
    }

    pub(crate) fn refilled(&mut self, seat: usize) {
        self.allowed[seat] = ALL_RANKS;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Concealed {
    OpponentHand,
    Board,
    Stock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardOdds {
    pub card: Card,
    /// Probability conditional on the public exclusions we track, treating
    /// all otherwise compatible assignments as equally likely.
    pub probability: f64,
}

/// Identical information model for a human or bot in either seat. Hand
/// cards are set members, never facts about the order of another hand.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CardKnowledge {
    pub known_opponent_hand: Vec<Card>,
    pub unknown_opponent_hand: usize,
    pub stock_count: usize,
    pub hidden_count: [usize; 2],
    pub pile: Vec<Card>,
    /// All cleared cards were public plays or public reveals before clearing.
    pub cleared: Vec<Card>,
    /// Deck minus the viewing seat's hand and all remembered public cards.
    pub unknown: Vec<Card>,
    allowed_opponent_ranks: u16,
}

impl CardKnowledge {
    pub(crate) fn has_restricted_unknown_hand(&self) -> bool {
        self.unknown_opponent_hand > 0 && self.unknown.iter().any(|c| self.allowed_opponent_ranks & rank_bit(c.rank) == 0)
    }
    /// Returns per-identity odds for a uniformly selected *unknown* slot.
    /// No strategic inference from how the bot chooses equally legal actions.
    pub fn odds(&self, zone: Concealed) -> Vec<CardOdds> {
        let hands = self.unknown_opponent_hand;
        let outside = self.stock_count + self.hidden_count.iter().sum::<usize>();
        let zone_size = match zone {
            Concealed::OpponentHand => hands,
            Concealed::Board => self.hidden_count.iter().sum(),
            Concealed::Stock => self.stock_count,
        };
        let eligible = self.unknown.iter().filter(|card| self.allowed_opponent_ranks & rank_bit(card.rank) != 0).count();
        // Empty or malformed states (for example test fixtures containing
        // fewer than 52 cards) must not produce divisions or mislabelled odds.
        if zone_size == 0 || self.unknown.len() != hands + outside || eligible < hands {
            return Vec::new();
        }
        let hand_share = if hands == 0 { 0. } else { hands as f64 / eligible as f64 };
        self.unknown
            .iter()
            .copied()
            .map(|card| {
                let in_hand = if self.allowed_opponent_ranks & rank_bit(card.rank) != 0 { hand_share } else { 0. };
                let probability = match zone {
                    Concealed::OpponentHand => in_hand / hands as f64,
                    Concealed::Board | Concealed::Stock => (1. - in_hand) / outside as f64,
                };
                CardOdds { card, probability }
            })
            .filter(|odd| odd.probability > 0.)
            .collect()
    }
}

impl Game {
    /// View a seat's own information. The odds read no values from either
    /// face-down row, the stock, or the other player's private hand.
    pub fn card_knowledge(&self, seat: usize) -> Option<CardKnowledge> {
        let own = self.players.get(seat)?;
        let other = 1 - seat;
        let hidden_count = std::array::from_fn(|i| self.players[i].hidden.len());
        let mut exact = self.memory.picked_up[other].clone();
        let public = own.hand.iter().chain(self.players.iter().flat_map(|p| &p.open)).chain(&self.pile).chain(&self.discarded);
        let mut seen: u64 = 0;
        let bit = |card: &Card| 1u64 << card.deck_index();
        for card in public.chain(&exact) {
            seen |= bit(card);
        }
        // Enumeration order is rank-first for analysis, unlike the physical
        // shuffle and atlas order. Preserve the observed rank/suit sorting.
        let mut unknown: Vec<Card> =
            Rank::ALL.into_iter().flat_map(|rank| Suit::ALL.map(|suit| Card::new(rank, suit))).filter(|c| seen & bit(c) == 0).collect();
        let mut unknown_hand = self.players[other].hand.len().saturating_sub(exact.len());
        let outside = self.stock.len() + hidden_count.iter().sum::<usize>();
        let allowed = self.memory.allowed[other];
        // Saturated eligible pool identifies its owners without identifying
        // slot positions. Includes the stock-and-reserves-exhausted case.
        if unknown_hand > 0
            && unknown.len() == unknown_hand + outside
            && unknown.iter().filter(|c| allowed & rank_bit(c.rank) != 0).count() == unknown_hand
        {
            unknown.retain(|c| {
                if allowed & rank_bit(c.rank) != 0 {
                    exact.push(*c);
                    false
                } else {
                    true
                }
            });
            unknown_hand = 0;
        }
        exact.sort_unstable_by_key(|c| (c.rank, c.suit));
        Some(CardKnowledge {
            known_opponent_hand: exact,
            unknown_opponent_hand: unknown_hand,
            stock_count: self.stock.len(),
            hidden_count,
            pile: self.pile.clone(),
            cleared: self.discarded.clone(),
            unknown,
            allowed_opponent_ranks: allowed,
        })
    }

    /// Persist exact ownership proven to the other seat before a private
    /// draw invalidates any general restriction on the current hand.
    pub(crate) fn retain_inferred_opponent_hand(&mut self, player: usize) {
        if let Some(view) = self.card_knowledge(1 - player) {
            self.memory.picked_up[player] = view.known_opponent_hand;
        }
    }

    /// Derive exclusions only from public rules. Checking whether this player
    /// actually had a legal play under House would leak their private hand.
    pub(crate) fn remember_forced_no_play(&mut self) {
        if !self.rules().requires_blocked_play() || self.zone() != Zone::Hand {
            return;
        }
        let Some(top) = self.pile.last().map(|card| card.rank) else {
            return;
        };
        let allowed = Rank::ALL.into_iter().filter(|&rank| !crate::plays_on(rank, Some(top))).fold(0, |mask, rank| mask | rank_bit(rank));
        self.memory.restrict(self.turn, allowed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    #[test]
    fn both_seats_are_blind_to_all_concealed_permutations() {
        for seat in 0..2 {
            let a = Game::new(1);
            let mut b = a.clone();
            let other = 1 - seat;
            std::mem::swap(&mut b.players[other].hand[0], &mut b.stock[0]);
            std::mem::swap(&mut b.players[seat].hidden[0], &mut b.stock[1]);
            std::mem::swap(&mut b.players[other].hidden[0], &mut b.stock[2]);
            b.stock.reverse();
            let av = a.card_knowledge(seat).unwrap();
            let bv = b.card_knowledge(seat).unwrap();
            assert_eq!(av, bv);
            assert!(av.known_opponent_hand.is_empty());
            assert_eq!(av.unknown_opponent_hand, 3);
            assert_eq!(av.unknown.len(), 43);
            for zone in [Concealed::OpponentHand, Concealed::Board, Concealed::Stock] {
                assert_eq!(av.odds(zone), bv.odds(zone));
                assert!((av.odds(zone).iter().map(|odd| odd.probability).sum::<f64>() - 1.).abs() < 1e-10);
            }
        }
        assert!(Game::new(5).card_knowledge(2).is_none());
    }

    fn fixture(hand: Vec<Card>, own: Vec<Card>, pile: Vec<Card>, extra: Option<Card>) -> Game {
        let mut g = Game::new(3);
        g.setup = false;
        g.turn = 1;
        g.players[0] = crate::Player { hand: own, open: vec![], hidden: vec![] };
        g.players[1] = crate::Player { hand, open: vec![], hidden: vec![] };
        g.pile = pile;
        g.stock = extra.into_iter().collect();
        let public = g.players.iter().flat_map(|p| p.hand.iter()).chain(&g.stock).chain(&g.pile);
        let accounted: Vec<_> = public.copied().collect();
        g.discarded = (2..=14).flat_map(|rank| (0..4).map(move |suit| c(rank, suit))).filter(|card| !accounted.contains(card)).collect();
        g
    }

    #[test]
    fn public_setup_swap_reveals_human_hand_contents_to_bot() {
        let mut g = Game::new(1);
        let incoming = g.players[0].open[0];
        let outgoing = g.players[0].hand[0];
        assert!(g.swap_open(0, 0));
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, vec![incoming]);
        assert!(!g.card_knowledge(1).unwrap().unknown.contains(&outgoing));
        assert!(g.swap_open(0, 0));
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, vec![outgoing]);
        assert!(!g.card_knowledge(1).unwrap().unknown.contains(&incoming));
    }

    #[test]
    fn known_pickups_work_with_unseen_cards_and_disappear_when_played() {
        let mut g = fixture(vec![c(3, 0), c(5, 0)], vec![c(7, 0)], vec![c(9, 0)], Some(c(5, 1)));
        assert!(g.pickup());
        let k = g.card_knowledge(0).unwrap();
        assert_eq!(k.known_opponent_hand, vec![c(9, 0)]);
        assert_eq!(k.unknown_opponent_hand, 2);
        assert_eq!(k.odds(Concealed::OpponentHand).len(), 3);
        g.turn = 1;
        assert!(g.play(&[2]));
        let k = g.card_knowledge(0).unwrap();
        assert_eq!(k.known_opponent_hand, vec![c(3, 0), c(5, 0), c(5, 1)]);
        assert_eq!(k.unknown_opponent_hand, 0);
        assert!(k.pile.contains(&c(9, 0)));
    }

    #[test]
    fn failed_gamble_reveals_exact_card_and_restricts_original_hand() {
        let mut g = fixture(vec![c(3, 0)], vec![c(7, 0)], vec![c(9, 0)], Some(c(4, 0)));
        assert!(g.gamble());
        let k = g.card_knowledge(0).unwrap();
        assert_eq!(k.known_opponent_hand, vec![c(3, 0), c(4, 0), c(9, 0)]);
        assert_eq!(k.unknown_opponent_hand, 0);
        assert!(k.odds(Concealed::Stock).is_empty());
    }

    #[test]
    fn voluntary_house_actions_cannot_reveal_whether_a_hand_was_blocked() {
        for special in [c(2, 0), c(10, 0), c(14, 0)] {
            for gamble in [false, true] {
                let mut a = fixture(vec![c(3, 0)], vec![c(7, 0)], vec![c(9, 0)], Some(c(4, 0)));
                a.rules = crate::RuleSet::House;
                a.discarded.retain(|card| *card != special);
                a.players[0].hidden.push(special);
                let mut b = a.clone();
                b.players[0].hidden[0] = c(3, 0);
                b.players[1].hand[0] = special;
                assert!(!a.can_play(0) && b.can_play(0));
                for game in [&mut a, &mut b] {
                    assert!(if gamble { game.gamble() } else { game.pickup() });
                    assert_eq!(game.turn, 0);
                    let k = game.card_knowledge(0).unwrap();
                    let known = if gamble { vec![c(4, 0), c(9, 0)] } else { vec![c(9, 0)] };
                    assert_eq!(k.known_opponent_hand, known);
                    assert_eq!(k.unknown_opponent_hand, 1);
                    assert!(k.odds(Concealed::OpponentHand).iter().any(|odd| odd.card == special));
                }
                assert_eq!(a.observation(), b.observation());
            }
        }
    }

    #[test]
    fn known_and_excluded_cards_leave_calibrated_rank_distributions() {
        let mut g = fixture(vec![c(3, 0)], vec![c(7, 0)], vec![c(9, 0)], Some(c(8, 0)));
        let extra_hidden = c(14, 0);
        g.players[0].hidden.push(extra_hidden);
        g.discarded.retain(|card| *card != extra_hidden);
        assert!(g.pickup());
        let k = g.card_knowledge(0).unwrap();
        assert_eq!(k.known_opponent_hand, vec![c(9, 0)]);
        assert_eq!(
            k.odds(Concealed::OpponentHand),
            vec![CardOdds { card: c(3, 0), probability: 0.5 }, CardOdds { card: c(8, 0), probability: 0.5 },]
        );
        assert_eq!(
            k.odds(Concealed::Board),
            vec![
                CardOdds { card: c(3, 0), probability: 0.25 },
                CardOdds { card: c(8, 0), probability: 0.25 },
                CardOdds { card: c(14, 0), probability: 0.5 },
            ]
        );
    }

    #[test]
    fn private_refill_does_not_forget_previously_proven_ownership() {
        let mut g = fixture(vec![c(3, 0)], vec![c(7, 0)], vec![c(12, 0)], Some(c(13, 0)));
        let extra_hidden = c(14, 0);
        let extra_stock = c(13, 1);
        g.players[0].hidden.push(extra_hidden);
        g.stock.push(extra_stock);
        g.discarded.retain(|c| *c != extra_hidden && *c != extra_stock);
        assert!(g.pickup());
        assert_eq!(g.card_knowledge(0).unwrap().known_opponent_hand, vec![c(3, 0), c(12, 0)]);
        g.turn = 1;
        assert!(g.play(&[1]));
        let view = g.card_knowledge(0).unwrap();
        assert_eq!(view.known_opponent_hand, vec![c(3, 0)]);
        assert_eq!(view.unknown_opponent_hand, 2);
        // Neither the private refill identities nor the remaining face-down
        // location can be distinguished by the observer.
        assert_eq!(view.odds(Concealed::OpponentHand).len(), 3);
    }

    #[test]
    fn blind_failure_and_burn_keep_public_identities() {
        let mut g = fixture(vec![], vec![c(7, 0)], vec![c(9, 0)], Some(c(8, 0)));
        let blind = c(6, 0);
        g.players[1].hidden.push(blind);
        g.discarded.retain(|card| *card != blind);
        assert!(g.play(&[0]));
        let k = g.card_knowledge(0).unwrap();
        assert_eq!(k.known_opponent_hand, vec![c(6, 0), c(9, 0)]);
        assert_eq!(k.hidden_count[1], 0);
        let mut g = fixture(vec![c(10, 0)], vec![c(7, 0)], vec![c(9, 0)], Some(c(8, 0)));
        assert!(g.play(&[0]));
        let k = g.card_knowledge(0).unwrap();
        assert!(k.pile.is_empty());
        assert!(k.cleared.ends_with(&[c(9, 0), c(10, 0)]));
    }

    #[test]
    fn seeded_matches_conserve_public_knowledge_in_both_seats() {
        for seed in 0..48 {
            let mut g = Game::new(seed);
            g.start();
            for _ in 0..10000 {
                for seat in 0..2 {
                    let k = g.card_knowledge(seat).unwrap();
                    let actual = &g.players[1 - seat].hand;
                    for card in &k.known_opponent_hand {
                        assert!(actual.contains(card), "seed {seed}: {k:?}");
                    }
                    assert_eq!(k.unknown_opponent_hand + k.known_opponent_hand.len(), actual.len());
                    let actual_unknown: Vec<_> = actual.iter().filter(|c| !k.known_opponent_hand.contains(c)).collect();
                    let odds = k.odds(Concealed::OpponentHand);
                    if !actual_unknown.is_empty() {
                        assert!((odds.iter().map(|o| o.probability).sum::<f64>() - 1.).abs() < 1e-10);
                        for card in actual_unknown {
                            assert!(odds.iter().any(|o| o.card == *card));
                        }
                    }
                }
                if g.winner.is_some() {
                    break;
                }
                assert!(g.bot_turn());
            }
            assert!(g.winner.is_some());
        }
    }
}
