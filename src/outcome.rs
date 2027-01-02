//! One-shot winner timeline. No painting or graphics API required.
use super::Table;

#[derive(Default)]
pub(super) enum Outcome {
    #[default]
    Waiting,
    Playing {
        seat: usize,
        began: f64,
    },
    Done,
}

impl Table {
    pub(super) fn update_outcome(&mut self, now: f64) {
        // A draw has no winner. The engine can name a winner before the
        // final flight, reveal and any pile sweep have actually finished.
        let Some(seat) = self.game.winner else { return };
        if !self.motion_settings.animated() {
            self.outcome = Outcome::Done;
        } else if matches!(self.outcome, Outcome::Waiting) && !self.in_motion(now) && !self.help {
            self.outcome = Outcome::Playing { seat, began: now };
        } else if let Outcome::Playing { began, .. } = self.outcome {
            if now - began >= DURATION {
                self.outcome = Outcome::Done;
            }
        }
    }
}

const DURATION: f64 = 1.45;

impl Outcome {
    pub(super) fn progress(&self, now: f64) -> Option<(usize, f32)> {
        if let Self::Playing { seat, began } = *self {
            Some((seat, ((now - began) / DURATION) as f32))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use palace::{Card, Rank, Suit};

    fn last_card(seat: usize, rank: Rank, reduced: bool) -> Table {
        let mut t = Table::new(0., reduced);
        t.game.setup = false;
        t.game.turn = seat;
        t.game.stock.clear();
        let p = &mut t.game.players[seat];
        p.hand.clear();
        p.open.clear();
        p.hidden = vec![Card::new(rank, Suit::Spades)];
        if seat == 0 {
            t.play(Some(0), 1.)
        } else {
            t.update_bot(1.)
        }
        assert_eq!(t.game.winner, Some(seat));
        t
    }

    #[test]
    fn both_seats_wait_for_reveal_and_sweep_and_play_once() {
        for seat in 0..=1 {
            let mut t = last_card(seat, Rank::Ten, false);
            for now in [1.01, 1.31, 1.9] {
                t.advance_motion(now);
                t.update_outcome(now);
                assert!(matches!(t.outcome, Outcome::Waiting));
            }
            t.advance_motion(2.1);
            t.update_outcome(2.1);
            assert!(matches!(t.outcome, Outcome::Playing { seat: s, .. } if s == seat));
            t.update_outcome(3.);
            t.update_outcome(3.6);
            t.update_outcome(5.);
            assert!(matches!(t.outcome, Outcome::Done));
        }
    }

    #[test]
    fn failed_blind_keeps_pickup_out_of_the_sorted_hand_until_landing() {
        let mut t = Table::new(0., false);
        t.game.setup = false;
        t.game.turn = 0;
        t.game.players[0].hand =
            vec![Card::new(Rank::Six, Suit::Spades), Card::new(Rank::Four, Suit::Hearts), Card::new(Rank::Five, Suit::Spades)];
        t.game.pile = vec![Card::new(Rank::King, Suit::Clubs)];
        t.game.stock = vec![Card::new(Rank::Three, Suit::Diamonds)];
        let before = t.hand_row(0);
        t.play(None, 1.);
        assert!(t.animations.flipping());
        assert_eq!(t.visible_hand(0), 3);
        assert_eq!(t.hand_row(0), before);
        t.advance_motion(1.31);
        assert_eq!(t.visible_hand(0), 5);
        assert_eq!(t.hand_row(0).len(), 5);
    }

    #[test]
    fn reduced_motion_skips_or_cancels_and_new_game_resets() {
        for reduced in [false, true] {
            let mut t = last_card(0, Rank::Nine, reduced);
            t.advance_motion(1.31);
            t.update_outcome(1.31);
            assert_eq!(matches!(t.outcome, Outcome::Playing { .. }), !reduced);
            t.motion_settings.reduced = true;
            t.update_outcome(1.4);
            t.motion_settings.reduced = false;
            t.update_outcome(1.5);
            assert!(matches!(t.outcome, Outcome::Done));
            t.redeal(1.6);
            t.update_outcome(3.);
            assert!(matches!(t.outcome, Outcome::Waiting));
        }
    }
}
