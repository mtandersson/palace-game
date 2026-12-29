//! Project Hard's setup replay from public faces, counts, and event types only.
use super::bot_setup::PrepFrame;
use crate::{ease, layout, motion};
use macroquad::prelude::{vec2, Vec2};
use palace::hard_bot::{HardSetupChange, HardSetupState, HardSetupTrace};

const FLIGHT: f64 = 0.26;
const PAUSE: f64 = 0.13;
const REST: f64 = 0.07;

fn duration(change: HardSetupChange) -> f64 {
    match change {
        HardSetupChange::Stack { .. } => 2. * FLIGHT + REST,
        _ => FLIGHT + REST,
    }
}

pub(super) fn end(trace: &HardSetupTrace) -> f64 {
    motion::DEAL_DURATION
        + if trace.steps.is_empty() { 0. } else { PAUSE + trace.steps.iter().map(|step| duration(step.change)).sum::<f64>() }
}

fn slots(state: &HardSetupState) -> Vec<Vec2> {
    let bases = state.extra.iter().filter(|&&b| !b).count();
    let extras = state.open.len() - bases;
    let b = layout::board(1);
    if extras == 0 {
        return layout::row(b.card, bases, b.center, b.open[1], b.width, b.step);
    }
    let natural = bases.saturating_sub(1) as f32 * b.step + extras as f32 * b.extra;
    let scale = ((b.width - b.card) / natural).min(1.);
    let mut x = b.center - (b.card + natural * scale) / 2.;
    state
        .extra
        .iter()
        .enumerate()
        .map(|(i, &extra)| {
            if i > 0 {
                x += (if extra { b.extra } else { b.step }) * scale;
            }
            vec2(x, b.open[1])
        })
        .collect()
}

fn stable(state: &HardSetupState) -> PrepFrame {
    let open = state.open.iter().copied().zip(slots(state)).map(Some).collect();
    PrepFrame { open, known: state.known_hand.clone(), moving: Vec::new(), opponent_hand: state.hand_count, stock: Some(state.stock_count) }
}

pub(super) fn frame(trace: &HardSetupTrace, elapsed: f64) -> PrepFrame {
    let mut remaining = elapsed - motion::DEAL_DURATION - PAUSE;
    let mut old = &trace.initial;
    if remaining < 0. {
        return stable(old);
    }

    let dock = layout::dock();
    let arc = |from: Vec2, to: Vec2, fraction: f32, bend: f32| {
        from.lerp(to, ease(fraction)) + vec2(0., bend * (fraction * std::f32::consts::PI).sin())
    };
    for step in &trace.steps {
        let next = &step.after;
        let time = duration(step.change);
        if remaining >= time {
            remaining -= time;
            old = next;
            continue;
        }

        let f = (remaining / FLIGHT).min(1.) as f32;
        return match step.change {
            HardSetupChange::Swap { at } if remaining < FLIGHT => {
                let mut out = stable(old);
                let (outgoing, point) = out.open[at].take().unwrap();
                // Only the card already seen on the table is face up in flight.
                out.moving.push((arc(point, dock, f, 27.), Some(outgoing)));
                out.moving.push((arc(dock, point, f, -27.), None));
                // Remove a single anonymous back for the outgoing hand card.
                out.opponent_hand -= 1;
                // Preserve visible membership where it fits, but don't
                // identify the departing face until the card lands.
                out.known.truncate(out.opponent_hand);
                out
            }
            HardSetupChange::Stack { inserted } if remaining < FLIGHT => {
                let mut out = stable(old);
                out.opponent_hand -= 1;
                out.known.truncate(out.opponent_hand);
                let new_slots = slots(next);
                for (i, entry) in out.open.iter_mut().enumerate() {
                    let after = i + usize::from(i >= inserted);
                    if let Some((_, point)) = entry {
                        *point = point.lerp(new_slots[after], ease(f));
                    }
                }
                out.moving.push((arc(dock, new_slots[inserted], f, -28.), None));
                out
            }
            HardSetupChange::Stack { .. } if remaining < 2. * FLIGHT => {
                let mut out = stable(next);
                // The card leaving the stock is anonymous for the entire effect.
                out.opponent_hand -= 1;
                out.moving.push((arc(layout::stock(), dock, ((remaining - FLIGHT) / FLIGHT) as f32, -40.), None));
                out
            }
            HardSetupChange::Return { from, count } if remaining < FLIGHT => {
                let mut out = stable(old);
                let new_slots = slots(next);
                for (i, entry) in out.open.iter_mut().enumerate() {
                    if (from..from + count).contains(&i) {
                        let (card, point) = entry.take().unwrap();
                        let landing = dock + vec2((i - from) as f32 * 11., 0.);
                        out.moving.push((arc(point, landing, f, 18.), Some(card)));
                    } else if let Some((_, point)) = entry {
                        let after = if i < from { i } else { i - count };
                        *point = point.lerp(new_slots[after], ease(f));
                    }
                }
                out
            }
            HardSetupChange::Sort if remaining < FLIGHT => {
                let mut out = stable(old);
                let points = slots(next);
                for (card, point) in out.open.iter_mut().flatten() {
                    let target = next.open.iter().position(|c| c == card).unwrap();
                    *point = point.lerp(points[target], ease(f));
                }
                out
            }
            _ => stable(next),
        };
    }
    stable(old)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        controller::{Difficulty, Input, Table},
        PLAY,
    };
    use palace::{hard_bot::TableBot, DealSize, RuleSet};

    #[test]
    fn native_hard_replays_stacks_and_anonymous_draws_without_early_faces() {
        for size in [3, 4].map(|n| DealSize::new(n).unwrap()) {
            let (mut table, index) = (0..256)
                .find_map(|seed| {
                    let t = Table::from_seed_with_opponent(0., false, RuleSet::House, size, seed, Difficulty::Hard);
                    let trace = t.hard_setup.as_ref().unwrap();
                    trace
                        .steps
                        .iter()
                        .enumerate()
                        .find_map(|(i, s)| {
                            let HardSetupChange::Stack { inserted } = s.change else { return None };
                            let prior = if i == 0 { &trace.initial } else { &trace.steps[i - 1].after };
                            (!prior.known_hand.contains(&s.after.open[inserted])).then_some(i)
                        })
                        .map(|i| (t, i))
                })
                .unwrap();
            table.counting = true;
            let trace = table.hard_setup.as_ref().unwrap();
            let beginning = motion::DEAL_DURATION + PAUSE;
            let start = beginning + trace.steps[..index].iter().map(|s| duration(s.change)).sum::<f64>();
            let sample = trace.steps[index].clone();
            let prior = if index == 0 { &trace.initial } else { &trace.steps[index - 1].after };
            let HardSetupChange::Stack { inserted } = sample.change else { unreachable!() };
            let incoming = sample.after.open[inserted];
            assert_eq!(table.frame(Vec2::ZERO, beginning - 0.02).hand_sizes[1], size.get());
            assert_eq!(table.frame(Vec2::ZERO, beginning - 0.02).stock, trace.initial.stock_count);
            let stock = prior.stock_count;
            let before_stack = table.frame(Vec2::ZERO, start + FLIGHT * 0.5);
            assert_eq!(before_stack.stock, stock);
            assert!(!before_stack.controls.play.enabled);
            assert!(before_stack.flights.iter().all(|f| f.face.is_none()));
            assert!(!before_stack.cards.iter().any(|c| c.at.y == 214. && c.face == Some(incoming)));
            drop(before_stack);
            table.step(Input { confirm: true, ..Input::default() }, start + FLIGHT * 0.6);
            assert!(table.game.setup);
            let draw = table.frame(Vec2::ZERO, start + FLIGHT * 1.5);
            assert_eq!(draw.stock, stock - 1);
            assert!(draw.cards.iter().any(|c| c.at.y == 214. && c.face == Some(incoming)));
            assert_eq!(draw.flights.len(), 1);
            assert_eq!(draw.flights[0].face, None);
            drop(draw);
            let settled = table.bot_prep_end() + 0.01;
            let ready = table.frame(Vec2::ZERO, settled);
            assert!(ready.controls.play.enabled && ready.flights.is_empty());
            assert_eq!(ready.hand_sizes[1], table.game.players[1].hand.len());
            assert_eq!(ready.stock, table.game.stock.len());
            assert!(ready.cards.iter().filter(|card| card.at.y == 107.).filter_map(|card| card.face).eq(table
                .game
                .card_knowledge(0)
                .unwrap()
                .known_opponent_hand));
            drop(ready);
            table.step(Input { click: true, pointer: vec2(PLAY.x + 5., PLAY.y + 5.), ..Input::default() }, settled);
            assert!(!table.game.setup);
        }
    }

    #[test]
    fn desktop_medium_uses_archived_policy_and_starts_fresh_per_deal() {
        for n in [3, 4] {
            let size = DealSize::new(n).unwrap();
            let (seed, reference, mut expected) = (0..256)
                .find_map(|seed| {
                    let (mut game, bot, _) = TableBot::deal_medium(seed, size).unwrap();
                    game.start();
                    (game.turn == 1).then_some((seed, game, bot))
                })
                .unwrap();
            let mut reference = reference;
            assert!(reference.bot_turn_with(&mut expected).is_ok());
            for _ in 0..2 {
                let mut table = Table::from_seed_with_opponent(0., true, RuleSet::House, size, seed, Difficulty::Medium);
                assert!(table.frame(Vec2::ZERO, 0.).flights.is_empty());
                table.step(Input { confirm: true, ..Input::default() }, 1.);
                table.step(Input::default(), 2.);
                assert_eq!(table.game.observation(), reference.observation());
            }
        }
    }
}
