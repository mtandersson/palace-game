//! House development candidates, not part of the default desktop policy.
//!
//! A ten can remove any pile *and* retain the lead when there is no
//! longer a stock to fall back on. A failure now is sometimes cheaper:
//! the cards picked up go into hand, not permanently out of play. Aces
//! similarly retain a high threshold once the stock runs out.
//! Five cards is a development heuristic, not a rule or a proof of value.
use super::{Action, Observation, Phase, Rank, RuleSet, VisibleZone, Zone};

/// An override of an incumbent decision, not a second legal-action generator.
pub fn preserve_tens(v: &Observation, incumbent: &Action) -> Option<Action> {
    preserve(v, incumbent, |rank| rank == Rank::Ten)
}

/// Also save aces. An ace-high straight starts below ace; don't break it.
pub fn preserve_aces(v: &Observation, incumbent: &Action) -> Option<Action> {
    preserve(v, incumbent, |rank| matches!(rank, Rank::Ten | Rank::Ace))
}

/// Wider ablation, including high runs whose *lowest* card is a face card.
pub fn preserve_high(v: &Observation, incumbent: &Action) -> Option<Action> {
    preserve(v, incumbent, |rank| rank >= Rank::Ten)
}

fn preserve(v: &Observation, incumbent: &Action, protect: impl FnOnce(Rank) -> bool) -> Option<Action> {
    if v.rules != RuleSet::House || v.stock_count < 5 || v.phase != Phase::Play(Zone::Hand) {
        return None;
    }
    // With stock left neither player has played any face-down cards yet;
    // the public row size therefore gives the original deal size.
    if !matches!(v.players[v.seat].hidden_count, 3 | 4) {
        return None;
    }
    let Action::Play { from: VisibleZone::Hand, slots } = incumbent else { return None };
    let mut lowest = Rank::Ace;
    for &slot in slots {
        lowest = lowest.min(v.own_hand.get(slot)?.rank);
    }
    (!slots.is_empty() && protect(lowest) && v.legal_actions.contains(&Action::Gamble)).then_some(Action::Gamble)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::{
        house_ladder::{HouseV2, HouseV2Profile},
        Bot,
    };
    use crate::{DealSize, Game};

    #[test]
    fn only_override_legal_stock_moves_before_the_depletion_window() {
        for n in [3, 4] {
            let mut observed = false;
            for seed in 0..48 {
                let mut g = Game::with_observed_setup(seed, RuleSet::House, DealSize::new(n).unwrap());
                g.start();
                let mut bots = [HouseV2::new(1, HouseV2Profile::Guard), HouseV2::new(2, HouseV2Profile::Guard)];
                for _ in 0..512 {
                    if g.stock.len() < 5 || g.is_finished() {
                        break;
                    }
                    let v = g.observation();
                    let old = bots[v.seat].choose(&v).unwrap();
                    if let Some(action) = preserve_tens(&v, &old) {
                        observed = true;
                        assert_eq!(action, Action::Gamble);
                        assert_eq!(preserve_aces(&v, &old), Some(action.clone()));
                        assert_eq!(preserve_high(&v, &old), Some(action.clone()));
                        let mut changed = g.clone();
                        changed.stock.reverse();
                        changed.players[1 - v.seat].hidden.reverse();
                        assert_eq!(preserve_tens(&changed.observation(), &old), Some(action.clone()));
                        let mut altered = v.clone();
                        altered.stock_count = 5;
                        assert_eq!(preserve_tens(&altered, &old), Some(action.clone()));
                        altered.stock_count = 4;
                        assert_eq!(preserve_tens(&altered, &old), None);
                        altered = v.clone();
                        altered.rules = RuleSet::Standard;
                        assert_eq!(preserve_tens(&altered, &old), None);
                        altered = v.clone();
                        altered.players[v.seat].hidden_count = 5;
                        assert_eq!(preserve_tens(&altered, &old), None);
                        altered = v.clone();
                        altered.legal_actions.retain(|a| a != &Action::Gamble);
                        assert_eq!(preserve_tens(&altered, &old), None);
                        assert!(g.apply_action(&action));
                        break;
                    }
                    assert!(g.apply_action(&old));
                }
                if observed {
                    break;
                }
            }
            assert!(observed);
        }
    }
}
