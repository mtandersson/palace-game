//! Preserve high answers rather than spending all of them during the stock phase.
use super::{Action, Observation, Phase, Rank, RuleSet, VisibleZone, Zone};

/// If an incumbent wants to play a high straight (J-Q-K, Q-K-A or J-Q-K-A),
/// answer with its lowest card instead. With stock left, remaining high cards
/// can answer additional piles; never alter low runs or already-empty-stock play.
pub fn high_run(v: &Observation, incumbent: &Action) -> Option<Action> {
    if v.rules != RuleSet::House
        || v.stock_count == 0
        || v.phase != Phase::Play(Zone::Hand)
        || !matches!(v.players[v.seat].hidden_count, 3 | 4)
    {
        return None;
    }
    let Action::Play { from: VisibleZone::Hand, slots } = incumbent else { return None };
    if slots.len() < 3 {
        return None;
    }
    let mut low = Rank::Ace;
    let mut high = Rank::Jack;
    for &slot in slots {
        let rank = v.own_hand.get(slot)?.rank;
        low = low.min(rank);
        high = high.max(rank);
    }
    if low < Rank::Jack || low == high {
        return None;
    }
    // A one-card answer could itself be the fourth on the pile, retaining
    // the lead; this remains a legitimate benefit, not a reason to reject.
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
    use super::*;
    use crate::{Card, DealSize, Game, Suit};

    fn play(slots: &[usize]) -> Action {
        Action::Play { from: VisibleZone::Hand, slots: slots.to_vec() }
    }

    #[test]
    fn only_a_legal_low_single_in_a_high_run_while_stock_remains() {
        let mut game = Game::with_observed_setup(42, RuleSet::House, DealSize::STANDARD);
        game.start();
        let mut v = game.observation();
        v.own_hand = [Rank::Ace, Rank::Queen, Rank::King].map(|r| Card::new(r, Suit::Hearts)).to_vec();
        let run = play(&[0, 1, 2]);
        v.legal_actions = vec![run.clone(), play(&[0]), play(&[2])];
        assert_eq!(high_run(&v, &run), None);
        v.legal_actions.push(play(&[1]));
        assert_eq!(high_run(&v, &run), Some(play(&[1])));
        let mut variant = v.clone();
        variant.rules = RuleSet::Standard;
        assert_eq!(high_run(&variant, &run), None);
        variant = v.clone();
        variant.stock_count = 0;
        assert_eq!(high_run(&variant, &run), None);
        v.own_hand = [Rank::Nine, Rank::Seven, Rank::Eight].map(|r| Card::new(r, Suit::Hearts)).to_vec();
        assert_eq!(high_run(&v, &run), None);
        v.own_hand = [Suit::Spades, Suit::Clubs, Suit::Hearts].map(|s| Card::new(Rank::King, s)).to_vec();
        assert_eq!(high_run(&v, &run), None);
    }
}
