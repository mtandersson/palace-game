use super::{Action, Bot, HeuristicBot, Observation, Phase};
use crate::{
    neural_bot::{Network, NeuralBot},
    Zone,
};

/// Play conservatively through the stock, then use the Standard network
/// to manage the remaining hand. Table cards keep the simple policy.
pub struct StandardMedium {
    ordinary: HeuristicBot,
    hand: NeuralBot,
}

impl StandardMedium {
    pub fn new(seed: u64) -> Self {
        Self {
            ordinary: HeuristicBot::new(seed),
            hand: NeuralBot::new(Network::standard_embedded().expect("built-in Standard weights"), seed),
        }
    }
}

impl Bot for StandardMedium {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if view.stock_count == 0 && view.phase == Phase::Play(Zone::Hand) {
            return self.hand.choose(view);
        }
        self.ordinary.choose(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medium_changes_hand_play_after_the_stock_runs_out() {
        let mut game = crate::rl::standard_deal(42);
        let mut medium = StandardMedium::new(42);
        let mut easy = HeuristicBot::new(42);
        let mut saw_difference = false;
        for _ in 0..crate::rl::MAX_PLIES {
            if game.is_finished() {
                break;
            }
            let view = game.observation();
            if view.phase == Phase::Play(Zone::Hand) {
                let action = medium.choose(&view);
                if view.stock_count > 0 {
                    assert_eq!(action, easy.choose(&view));
                } else if action != easy.choose(&view) {
                    saw_difference = true;
                    break;
                }
            }
            game.try_bot_turn().unwrap();
        }
        assert!(saw_difference);
    }
}
