//! Observer-visible opening setup. Incoming cards remain anonymous until
//! they reach a public slot; no hand position is inferred from this trace.
use super::Table;
use crate::{ease, layout, motion, CW};
use macroquad::prelude::{vec2, Vec2};
use palace::{Card, Game, PublicBotSetup};

const PAUSE: f64 = 0.20;
const STEP: f64 = 0.43;
const FLIGHT: f64 = 0.34;
const SORT: f64 = 0.24;

pub(super) struct PrepFrame {
    pub open: Vec<Option<(Card, Vec2)>>,
    pub known: Vec<Card>,
    pub moving: Vec<(Vec2, Option<Card>)>,
    pub opponent_hand: usize,
    pub stock: Option<usize>,
}

fn has_sort(trace: &PublicBotSetup) -> bool {
    trace.final_slots.iter().enumerate().any(|(i, &j)| i != j)
}

fn end(trace: &PublicBotSetup) -> f64 {
    let moves = STEP * trace.swaps.len() as f64 + if has_sort(trace) { SORT } else { 0. };
    motion::DEAL_DURATION + if moves > 0. { PAUSE + moves } else { 0. }
}

pub(super) fn summary(game: &Game, hard: Option<&palace::hard_bot::HardSetupTrace>) -> Option<String> {
    if let Some(trace) = hard {
        let final_state = trace.final_state();
        let draws = trace.initial.stock_count - final_state.stock_count;
        let returns = returned_cards(final_state.known_hand.iter().copied());
        return if draws == 0 {
            returns
        } else {
            let cards = if draws == 1 { "card" } else { "cards" };
            let description = format!("Computer drew {draws} {cards} during setup.");
            Some(returns.map_or(description.clone(), |line| format!("{description} {line}")))
        };
    }
    returned_cards(game.public_bot_setup()?.swaps.iter().map(|step| step.outgoing))
}

fn returned_cards(cards: impl IntoIterator<Item = Card>) -> Option<String> {
    let names = cards
        .into_iter()
        .map(|c| {
            let suit = c.suit.label().chars().next().unwrap_or('?').to_ascii_uppercase();
            format!("{}{suit}", c.rank.label())
        })
        .collect::<Vec<_>>();
    (!names.is_empty()).then(|| format!("Computer returned to its hand: {}.", names.join(", ")))
}

impl Table {
    pub(super) fn bot_prep_end(&self) -> f64 {
        let elapsed = if self.bot_prep_skipped || !self.game.setup {
            motion::DEAL_DURATION
        } else {
            self.hard_setup
                .as_ref()
                .map(super::hard_prep::end)
                .unwrap_or_else(|| self.game.public_bot_setup().map_or(motion::DEAL_DURATION, end))
        };
        self.deal_began + elapsed
    }

    pub(super) fn bot_prep(&self, now: f64) -> Option<PrepFrame> {
        if self.reduced_motion || self.bot_prep_skipped || !self.game.setup || now >= self.bot_prep_end() {
            return None;
        }
        if let Some(trace) = self.hard_setup.as_ref() {
            return Some(super::hard_prep::frame(trace, now - self.deal_began));
        }
        let trace = self.game.public_bot_setup()?;
        let points = self.board_row(1, false);
        let mut open: Vec<_> = trace.initial_open.iter().copied().zip(points.iter().copied()).map(Some).collect();
        let mut known = Vec::new();
        let mut moving = Vec::new();
        let after_pause = now - self.deal_began - motion::DEAL_DURATION - PAUSE;
        for (i, change) in trace.swaps.iter().enumerate() {
            let time = after_pause - i as f64 * STEP;
            if time < 0. {
                break;
            }
            let at = points[change.slot];
            if time < FLIGHT {
                let p = (time / FLIGHT) as f32;
                // An anonymous dock beside the fan: neither flight pins
                // a card to any of the opponent's displayed or private slots.
                let hand = self.hand_row(1);
                let dock = hand.last().map_or_else(|| layout::hand_row(1, 1)[0] + vec2(150., 0.), |last| *last + vec2(CW + 17., 0.));
                let bend = vec2(0., 45. * (p * std::f32::consts::PI).sin());
                open[change.slot] = None;
                moving.push((at.lerp(dock, ease(p)) + bend, Some(change.outgoing)));
                moving.push((dock.lerp(at, ease(p)) - bend, None));
                break;
            }
            open[change.slot] = Some((change.incoming, at));
            known.push(change.outgoing);
        }
        let since_sort = after_pause - trace.swaps.len() as f64 * STEP;
        if since_sort >= 0. && has_sort(trace) {
            let p = ease((since_sort / SORT) as f32);
            for (i, entry) in open.iter_mut().enumerate() {
                if let Some((_, at)) = entry {
                    *at = points[i].lerp(points[trace.final_slots[i]], p);
                }
            }
        }
        known.sort_unstable_by_key(|card| (card.rank, card.suit));
        Some(PrepFrame { open, known, moving, opponent_hand: self.visible_hand(1), stock: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Input;
    use palace::{DealSize, RuleSet};

    fn deal(rules: RuleSet, size: DealSize, reduced: bool) -> Table {
        (0..256)
            .map(|seed| Table::from_seed(10., reduced, rules, size, seed))
            .find(|t| !t.game.public_bot_setup().unwrap().swaps.is_empty())
            .unwrap()
    }

    fn row_faces(t: &Table, now: f64, y: f32) -> Vec<Card> {
        t.frame(Vec2::ZERO, now).cards.into_iter().filter(|card| card.at.y == y).filter_map(|card| card.face).collect()
    }

    #[test]
    fn observer_sees_original_layout_then_only_the_public_side_of_each_exchange() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            for size in DealSize::ALL {
                let mut t = deal(rules, size, false);
                t.counting = true;
                let trace = t.game.public_bot_setup().unwrap().clone();
                let first = trace.swaps[0];
                let start = 10. + motion::DEAL_DURATION + PAUSE;
                assert_eq!(row_faces(&t, start - 0.05, 214.), trace.initial_open);
                assert!(row_faces(&t, start - 0.05, 107.).is_empty());
                assert!(!t.frame(Vec2::ZERO, start - 0.05).controls.play.enabled);
                t.step(Input { confirm: true, ..Input::default() }, start + 0.01);
                assert!(t.game.setup && t.selected.is_empty());

                let air = t.frame(Vec2::ZERO, start + 0.1);
                assert_eq!(air.flights.iter().map(|card| card.face).collect::<Vec<_>>(), [Some(first.outgoing), None]);
                assert!(!air.cards.iter().any(|c| c.face == Some(first.incoming)));
                assert!(row_faces(&t, start + 0.1, 107.).is_empty());
                let at = start + FLIGHT + 0.02;
                assert!(row_faces(&t, at, 214.).contains(&first.incoming));
                assert_eq!(row_faces(&t, at, 107.), [first.outgoing]);
                assert!(!t.frame(Vec2::ZERO, at).controls.play.enabled);
                let final_at = t.bot_prep_end() + 0.01;
                assert_eq!(row_faces(&t, final_at, 214.), t.game.players[1].open);
                assert_eq!(row_faces(&t, final_at, 107.), t.game.card_knowledge(0).unwrap().known_opponent_hand);
                let settled = t.frame(Vec2::ZERO, final_at);
                assert!(settled.controls.play.enabled);
                assert!(!settled.message.starts_with("Computer returned to its hand:"));
                assert_eq!(t.game.stock.len(), 52 - 6 * t.game.deal_size().get());
                t.step(Input { confirm: true, ..Input::default() }, final_at);
                assert!(!t.game.setup);
            }
        }
    }

    #[test]
    fn prep_frames_are_independent_of_every_private_order() {
        let mut t = deal(RuleSet::House, DealSize::new(8).unwrap(), false);
        t.counting = true;
        let samples = [10.5, 10.85, 11.1, 11.32, t.bot_prep_end() + 0.01];
        let mut permuted = deal(RuleSet::House, DealSize::new(8).unwrap(), false);
        permuted.counting = true;
        assert_eq!(t.game.stock, permuted.game.stock);
        permuted.game.stock.reverse();
        permuted.game.players[1].hand.reverse();
        permuted.game.players[1].hidden.reverse();
        permuted.game.players[0].hidden.reverse();
        for now in samples {
            assert_eq!(t.frame(Vec2::ZERO, now), permuted.frame(Vec2::ZERO, now));
        }
    }

    #[test]
    fn reduced_motion_shows_the_public_summary_and_never_replays_prep() {
        let mut t = deal(RuleSet::Standard, DealSize::STANDARD, true);
        let trace = t.game.public_bot_setup().unwrap().clone();
        let start = 10. + motion::DEAL_DURATION + PAUSE;
        let frame = t.frame(Vec2::ZERO, 10.01);
        assert!(frame.flights.is_empty() && frame.controls.play.enabled);
        assert!(frame.message.starts_with("Computer returned to its hand:"));
        assert_eq!(row_faces(&t, 10.01, 214.), t.game.players[1].open);
        t.counting = true;
        assert_eq!(row_faces(&t, 10.01, 107.).len(), trace.swaps.len());
        t.step(Input { motion: true, ..Input::default() }, start);
        assert!(!t.reduced_motion && t.bot_prep(start).is_none());
        assert_eq!(row_faces(&t, start, 107.).len(), trace.swaps.len());
    }
}
