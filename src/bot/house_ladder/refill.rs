//! House's deterministic reserve policy after stock starts running out.
//! Input: incumbent legal choice, seat-visible information and a reservation type.
//! Caller preserves cycle-defense history and skips repeated positions. Never use concealed values or the order of the stock.
use super::{Action, Observation, Phase, Rank, RuleSet, VisibleZone, Zone};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReservePlay {
    DensePair,
    DenseRun,
    SeparateTens,
}

/// A single ten clears exactly as well as a pair and leaves a second
/// independent clear in reserve. For non-clearing high groups/run plays,
/// defer spending the whole group only while the hand is still large.
pub fn propose(v: &Observation, incumbent: &Action, option: ReservePlay) -> Option<Action> {
    let own = v.players.get(v.seat)?;
    let opp = &v.players[1 - v.seat];
    if v.rules != RuleSet::House
        || v.phase != Phase::Play(Zone::Hand)
        || v.winner.is_some()
        || own.hidden_count == 0
        || opp.hand_count + opp.open.len() + opp.hidden_count <= 1
        || !v.legal_actions.contains(incumbent)
    {
        return None;
    }
    let Action::Play { from: VisibleZone::Hand, slots } = incumbent else { return None };
    if slots.len() < 2 {
        return None;
    }
    let first = v.own_hand.get(slots[0])?.rank;
    let (mut low, mut high) = (first, first);
    for &slot in &slots[1..] {
        let rank = v.own_hand.get(slot)?.rank;
        low = low.min(rank);
        high = high.max(rank);
    }
    if option == ReservePlay::SeparateTens {
        if low != Rank::Ten || high != low {
            return None;
        }
    } else {
        if v.stock_count != 0 || own.hand_count <= own.hidden_count {
            return None;
        }
        if option == ReservePlay::DensePair {
            if low != high || low < Rank::Eight || low == Rank::Ten {
                return None;
            }
            let tail = v.pile.iter().rev().take_while(|c| c.rank == low).take(4).count();
            if slots.len() + tail >= 4 {
                return None;
            }
        } else if low < Rank::Jack || low == high || slots.len() < 3 {
            return None;
        }
    }
    v.legal_actions
        .iter()
        .find(|action| {
            matches!(action,
                Action::Play { from: VisibleZone::Hand, slots: single }
                if single.len() == 1 && v.own_hand.get(single[0]).is_some_and(|c| c.rank == low)
            )
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::{ReservePlay::*, *};
    use crate::{Card, DealSize, Game, Suit};

    fn play(slots: &[usize]) -> Action {
        Action::Play { from: VisibleZone::Hand, slots: slots.to_vec() }
    }

    fn hand(ranks: [Rank; 4]) -> Observation {
        let mut game = Game::with_observed_setup(42, RuleSet::House, DealSize::STANDARD);
        game.start();
        let mut v = game.observation();
        v.stock_count = 0;
        v.own_hand = ranks.into_iter().zip(Suit::ALL).map(|(r, s)| Card::new(r, s)).collect();
        v.players[v.seat].hand_count = v.own_hand.len();
        v.legal_actions = vec![play(&[0]), play(&[1]), play(&[0, 1])];
        v
    }

    #[test]
    fn withhold_a_high_duplicate_but_do_not_prevent_a_clear() {
        let mut v = hand([Rank::Eight, Rank::Eight, Rank::Two, Rank::King]);
        let pair = play(&[0, 1]);
        assert_eq!(propose(&v, &pair, DensePair), Some(play(&[0])));
        assert_eq!(propose(&v, &pair, DenseRun), None);
        v.pile = [Suit::Diamonds, Suit::Clubs].map(|s| Card::new(Rank::Eight, s)).to_vec();
        assert_eq!(propose(&v, &pair, DensePair), None);
        v.pile.clear();
        v.own_hand[0].rank = Rank::Seven;
        v.own_hand[1].rank = Rank::Seven;
        assert_eq!(propose(&v, &pair, DensePair), None);
    }

    #[test]
    fn dense_run_uses_the_lowest_legal_single_not_the_first_slot() {
        let mut v = hand([Rank::King, Rank::Jack, Rank::Queen, Rank::Two]);
        let run = play(&[0, 1, 2]);
        v.legal_actions = vec![run.clone(), play(&[0]), play(&[1])];
        assert_eq!(propose(&v, &run, DenseRun), Some(play(&[1])));
        assert_eq!(propose(&v, &run, DensePair), None);
        v.legal_actions.pop();
        assert_eq!(propose(&v, &run, DenseRun), None);
    }

    #[test]
    fn clear_once_per_ten_even_with_stock_left() {
        let mut v = hand([Rank::Ten, Rank::Ten, Rank::Three, Rank::Queen]);
        let pair = play(&[0, 1]);
        assert_eq!(propose(&v, &pair, SeparateTens), Some(play(&[0])));
        assert_eq!(propose(&v, &pair, DensePair), None);
        v.stock_count = 1;
        assert_eq!(propose(&v, &pair, SeparateTens), Some(play(&[0])));
        v.players[v.seat].hidden_count = 0;
        assert_eq!(propose(&v, &pair, SeparateTens), None);
    }

    #[test]
    fn defer_to_incumbent_for_standard_sparse_hands_or_an_immediate_threat() {
        let v = hand([Rank::King, Rank::King, Rank::Three, Rank::Queen]);
        let pair = play(&[0, 1]);
        let mut changed = v.clone();
        changed.rules = RuleSet::Standard;
        assert_eq!(propose(&changed, &pair, DensePair), None);
        changed = v.clone();
        changed.stock_count = 1;
        assert_eq!(propose(&changed, &pair, DensePair), None);
        changed = v.clone();
        changed.players[v.seat].hidden_count = 4;
        assert_eq!(propose(&changed, &pair, DensePair), None);
        changed = v.clone();
        let rival = &mut changed.players[1 - v.seat];
        rival.open.clear();
        rival.hidden_count = 1;
        rival.hand_count = 0;
        assert_eq!(propose(&changed, &pair, DensePair), None);
    }
}
