//! Table lighting and deterministic motion. No game state, timers or RNG.
use super::{box_rect, ease, layout, render::suit, CW, GOLD, LINE};
#[cfg(test)]
use super::{PILE, STOCK};
use cardkit::animation::{Animation, Deal, DealPhase, Flip, Projection, Timeline};
use macroquad::prelude::*;
use palace::Card;

/// A transfer contains only the visible public stack, never a hand card.
pub(super) struct Pickup {
    pub count: usize,
    pub top: Card,
    pub takes_off: f32,
    landing: Vec2,
}

impl Pickup {
    pub const REVEAL_PORTION: f32 = 0.62;

    pub fn new(count: usize, top: Card, landing: Vec2, revealed: bool) -> Self {
        // Preserve the established 0.29 s input lock. A failed reveal uses
        // the first phase to turn face up and settle before the stack lifts.
        Self { count, top, landing, takes_off: if revealed { Self::REVEAL_PORTION } else { 0. } }
    }

    pub fn position(&self, progress: f32) -> Option<Vec2> {
        if progress < self.takes_off {
            return None;
        }
        let mut sequence = Timeline::default();
        sequence.then(self.takes_off.into());
        let travel = sequence.then(1. - f64::from(self.takes_off)).progress(progress.into()) as f32;
        let lift = (travel * std::f32::consts::PI).sin();
        Some(layout::pile().lerp(self.landing, ease(travel)) + vec2(16. * lift, -16. * lift))
    }
}

/// A pre-baked pool of light with an inset brass rail. Keep the four corners
/// transparent. The camera scales this with the same geometry as every card.
pub(super) fn felt() -> Texture2D {
    const WIDTH: u16 = 938;
    const HEIGHT: u16 = 573;
    let mut rgba = Vec::with_capacity(WIDTH as usize * HEIGHT as usize * 4);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let dx = (x as f32 + 0.5 - WIDTH as f32 / 2.).abs();
            let dy = (y as f32 + 0.5 - HEIGHT as f32 / 2.).abs();
            let corner = vec2(dx - 441., dy - 258.5);
            let edge = 28. - corner.max(Vec2::ZERO).length() - corner.max_element().min(0.);
            let light = (1. - 0.67 * (dx / 469.).powi(2) - 0.72 * (dy / 286.5).powi(2)).max(0.);
            let mut rgb = vec3(13., 44., 39.) + light * vec3(16., 40., 29.);
            if edge < 3. {
                rgb = vec3(109., 97., 64.);
            } else if edge < 5. {
                rgb = vec3(31., 53., 41.);
            } else if (8.0..9.3).contains(&edge) {
                rgb = vec3(61., 103., 81.);
            }
            rgba.extend([rgb.x as u8, rgb.y as u8, rgb.z as u8, (255. * edge.clamp(0., 1.)) as u8]);
        }
    }
    let tex = Texture2D::from_rgba8(WIDTH, HEIGHT, &rgba);
    tex.set_filter(FilterMode::Linear);
    tex
}

pub(super) fn draw_felt(tex: &Texture2D) {
    draw_texture(tex, 31., 76., WHITE);
    // Centred in the gaps around the stock and pile, clear of their labels.
    for y in [307., 426.] {
        draw_line(104., y, 896., y, 1., LINE);
        for x in [96., 904.] {
            suit(palace::Suit::Diamonds, vec2(x, y), 0.42, Color::from_rgba(181, 156, 100, 220));
        }
    }
}

/// Do not duplicate the top card carried by Flight. Only accept origins
/// provided by the caller's *visible* pre-play layout.
pub(super) fn group(cards: &[Card], origin: impl Fn(Card) -> Option<Vec2>) -> Vec<(Vec2, Card)> {
    let Some((_, rest)) = cards.split_last() else {
        return Vec::new();
    };
    rest.iter().filter_map(|&face| origin(face).map(|p| (p, face))).collect()
}

// The portrait renderer derives card size from its current row. Only the
// top-left position travels here, including when a group spreads in midair.
fn flight(from: Vec2, to: Vec2, duration: f64, elapsed: f64) -> (Vec2, f64) {
    use cardkit::animation::{Animation, Flight};
    let position = |p: Vec2| cardkit::Rect::new(p.x, p.y, 0., 0.);
    let frame = Flight::new(position(from), position(to), duration).with_easing(|t| f64::from(ease(t as f32))).sample(elapsed);
    (vec2(frame.bounds.x, frame.bounds.y), frame.linear)
}

/// Stagger at most 28% of the existing flight. Fan out even when every
/// played card comes from the same anonymous back, then collect on the pile.
pub(super) fn arc(from: Vec2, to: Vec2, t: f32, index: usize, last: usize, downward_play: bool) -> Vec2 {
    let span = (last as f32 * 0.12).min(0.28);
    let offset = index as f32 / last.max(1) as f32;
    let (at, f) = flight(from, to, (1. - span).into(), (t - span * offset).into());
    let spread = (index as f32 - last as f32 / 2.) * 32.;
    let f = f as f32;
    let lift = 4. * f * (1. - f);
    at + vec2(spread, if downward_play { 18. } else { -18. }) * lift
}

/// A single light pulse at impact, then two trailing outlines. The caller
/// draws the real stack above this only after a confirmed discard.
pub(super) fn burn(elapsed: f32, at: Vec2, sweep: f32) {
    let pulse = (elapsed / 0.34).clamp(0., 1.);
    if pulse < 1. {
        let color = Color { a: 1. - pulse, ..GOLD };
        let pile = box_rect(layout::pile());
        let center = pile.center();
        let pad = 5. + 13. * ease(pulse);
        draw_rectangle_lines(pile.x - pad, pile.y - pad, pile.w + 2. * pad, pile.h + 2. * pad, 2.5, color);
        for i in 0..12 {
            let theta = i as f32 * std::f32::consts::TAU / 12.;
            let dir = vec2(theta.cos(), theta.sin());
            let start = center + dir * (pile.h * 0.63 + 28. * ease(pulse));
            let end = start + dir * (10. - 6. * pulse);
            draw_line(start.x, start.y, end.x, end.y, 2., color);
        }
    }
    for (lag, alpha) in [(0.12, 0.24), (0.06, 0.5)] {
        if sweep > lag {
            let start = layout::pile().x;
            let x = start + (at.x - start) * ((sweep - lag) / sweep).powi(2);
            let size = box_rect(at);
            draw_rectangle_lines(x, at.y, size.w, size.h, 2., Color { a: alpha * (1. - sweep), ..GOLD });
        }
    }
}

/// Shared animation/input cutoff. Deal the large House tables within the
/// same window by shortening the stagger, not by jumping the last cards.
pub(super) const DEAL_DURATION: f64 = 0.76;
const FLIGHT_DURATION: f64 = 0.39;

fn schedule(cards: usize) -> Deal {
    Deal::fitted(cards, 0.019, DEAL_DURATION - FLIGHT_DURATION - 0.015, FLIGHT_DURATION)
}

pub(super) fn turn(phase: f32) -> cardkit::animation::FlipFrame {
    Flip { duration: 1., projection: Projection::Linear }.sample(phase.into())
}

/// Deal a round to alternating seats before moving to the next zone.
/// Only public faces and the human's own hand may turn during the flight.
pub(super) fn deal(target: Vec2, slot: usize, cards: usize, elapsed: f64, face: Option<Card>) -> (Vec2, Option<Card>, f32, bool) {
    let stock = layout::stock();
    let position = |p: Vec2| cardkit::Rect::new(p.x, p.y, 0., 0.);
    let frame = match schedule(cards).sample(slot, elapsed, position(stock), position(target), |t| f64::from(ease(t as f32))) {
        Some(DealPhase::Waiting) => return (stock, None, CW, false),
        Some(DealPhase::Flying(frame)) => frame,
        Some(DealPhase::Landed) | None => return (target, face, CW, true),
    };
    let pos = vec2(frame.bounds.x, frame.bounds.y);
    let flip = turn(if face.is_some() { ease((frame.linear as f32 - 0.48) / 0.45) } else { 0. });
    (pos, if flip.destination { face } else { None }, CW * flip.width_scale, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use palace::{Rank, Suit};

    #[test]
    fn longest_run_fans_even_from_a_single_origin_and_closes_on_time() {
        let from = vec2(370., 107.);
        for i in 0..8 {
            assert_eq!(arc(from, PILE, 0., i, 7, true), from);
            assert!(arc(from, PILE, 1., i, 7, true).distance(PILE) < 0.001);
        }
        let left = arc(from, PILE, 0.5, 0, 7, true);
        let right = arc(from, PILE, 0.5, 7, 7, true);
        assert!(right.x - left.x > 65.);
    }

    #[test]
    fn deal_preserves_backs_and_finishes_inside_the_original_lock() {
        let face = Some(Card::new(Rank::Six, Suit::Hearts));
        assert_eq!(schedule(18).track(1).unwrap().start(), 0.019);
        for size in 1..=8 {
            let cards = 6 * size;
            for i in 0..cards {
                let start = schedule(cards).track(i).unwrap().start();
                assert_eq!(deal(PILE, i, cards, start, face), (STOCK, None, CW, false));
                assert_eq!(deal(PILE, i, cards, start + 0.34, None).1, None);
                assert_eq!(deal(PILE, i, cards, start + 0.34, face).1, face);
                assert_eq!(deal(PILE, i, cards, DEAL_DURATION - 0.01, face), (PILE, face, CW, true));
            }
        }
    }
}
