//! Independent, composable House overrides for the stock phase.
//! Caller first chooses a legal move with the incumbent and uses that
//! move unchanged if an override returns None. Never inspect a live Game.
use super::{Action, Observation, Phase, Rank, RuleSet, VisibleZone, Zone};

struct Set<'a> {
    rank: Rank,
    slots: &'a [usize],
}

/// A same-rank play that would *not* retain the lead. Never break a run,
/// a ten, or the fourth contiguous card. No effect during blind play.
fn expendable_lead<'a>(v: &Observation, incumbent: &'a Action) -> Option<Set<'a>> {
    if v.rules != RuleSet::House
        || v.stock_count == 0
        || v.phase != Phase::Play(Zone::Hand)
        || !matches!(v.players[v.seat].hidden_count, 3 | 4)
    {
        return None;
    }
    let Action::Play { from: VisibleZone::Hand, slots } = incumbent else { return None };
    let rank = v.own_hand.get(*slots.first()?)?.rank;
    if rank == Rank::Ten || slots.iter().any(|&i| v.own_hand.get(i).is_none_or(|c| c.rank != rank)) {
        return None;
    }
    let tail = v.pile.iter().rev().take_while(|c| c.rank == rank).take(4).count();
    (tail + slots.len() < 4).then_some(Set { rank, slots })
}

/// Save a king/ace to challenge a future high pile. Like a ten, a high
/// card is harder to replace once the stock runs out, but unlike a ten
/// we never surrender a fourth-card burn to protect it.
pub fn keep_courts(v: &Observation, incumbent: &Action) -> Option<Action> {
    if v.stock_count < 5 {
        return None;
    }
    let set = expendable_lead(v, incumbent)?;
    (set.rank >= Rank::King && v.legal_actions.contains(&Action::Gamble)).then_some(Action::Gamble)
}

/// A pair can answer twice. Prefer one high card now while the hand can
/// still be refilled. Preserve the previous policy for low or mixed cards.
pub fn split_reserve(v: &Observation, incumbent: &Action) -> Option<Action> {
    let set = expendable_lead(v, incumbent)?;
    if set.rank < Rank::Eight || set.slots.len() < 2 {
        return None;
    }
    v.legal_actions
        .iter()
        .find(|a| {
            matches!(a,
                Action::Play { from: VisibleZone::Hand, slots } if slots.as_slice() == &set.slots[..1]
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

    fn kings() -> Observation {
        let mut game = Game::with_observed_setup(42, RuleSet::House, DealSize::STANDARD);
        game.start();
        let mut v = game.observation();
        v.own_hand = vec![Card::new(Rank::King, Suit::Hearts), Card::new(Rank::King, Suit::Diamonds)];
        v.legal_actions = vec![play(&[0]), play(&[1]), play(&[0, 1]), Action::Gamble];
        v.stock_count = 5;
        v.pile = vec![Card::new(Rank::King, Suit::Spades)];
        v
    }

    #[test]
    fn king_pair_is_two_answers_unless_it_can_clear() {
        let mut v = kings();
        let pair = play(&[0, 1]);
        assert_eq!(keep_courts(&v, &pair), Some(Action::Gamble));
        assert_eq!(split_reserve(&v, &pair), Some(play(&[0])));
        v.stock_count = 4;
        assert_eq!(keep_courts(&v, &pair), None);
        v.stock_count = 5;
        v.pile.push(Card::new(Rank::King, Suit::Clubs));
        assert_eq!(keep_courts(&v, &pair), None);
        assert_eq!(split_reserve(&v, &pair), None);
    }

    #[test]
    fn do_not_invent_actions_or_override_unrelated_moves() {
        let pair = play(&[0, 1]);
        let mut v = kings();
        v.legal_actions = vec![pair.clone()];
        assert_eq!(keep_courts(&v, &pair), None);
        assert_eq!(split_reserve(&v, &pair), None);
        {
            let mut variant = kings();
            variant.rules = RuleSet::Standard;
            assert_eq!(keep_courts(&variant, &pair), None);
            assert_eq!(split_reserve(&variant, &pair), None);
            variant.rules = RuleSet::House;
            variant.stock_count = 0;
            assert_eq!(keep_courts(&variant, &pair), None);
            assert_eq!(split_reserve(&variant, &pair), None);
        }
        let v = kings();
        assert_eq!(split_reserve(&v, &Action::Gamble), None);
        assert_eq!(keep_courts(&v, &Action::PickUp), None);
    }

    #[test]
    fn neither_override_breaks_a_run() {
        let mut v = kings();
        v.own_hand = [Rank::Ace, Rank::Queen, Rank::King].map(|r| Card::new(r, Suit::Hearts)).to_vec();
        let run = play(&[0, 1, 2]);
        v.legal_actions.push(run.clone());
        assert_eq!(keep_courts(&v, &run), None);
        assert_eq!(split_reserve(&v, &run), None);
    }
}
