//! Table lighting and deterministic motion. No game state, timers or RNG.
use card_table::{Deal, DealFrame, DealPhase, DealTarget, Rect as MotionRect};
use macroquad::prelude::*;
use palace::Card;
use std::time::Duration;
use super::{ease, render::suit, CH, CW, GOLD, LINE, PILE, STOCK};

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
        if progress < self.takes_off { return None; }
        let travel = ((progress - self.takes_off) / (1. - self.takes_off)).clamp(0., 1.);
        let lift = (travel * std::f32::consts::PI).sin();
        Some(PILE.lerp(self.landing, ease(travel)) + vec2(16. * lift, -16. * lift))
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
    let Some((_, rest)) = cards.split_last() else { return Vec::new(); };
    rest.iter().filter_map(|&face| origin(face).map(|p| (p, face))).collect()
}

/// Stagger at most 28% of the existing flight. Fan out even when every
/// played card comes from the same anonymous back, then collect on the pile.
pub(super) fn arc(from: Vec2, to: Vec2, t: f32, index: usize, last: usize) -> Vec2 {
    let span = (last as f32 * 0.12).min(0.28);
    let offset = index as f32 / last.max(1) as f32;
    let f = ((t - span * offset) / (1. - span)).clamp(0., 1.);
    let spread = (index as f32 - last as f32 / 2.) * 32.;
    let lift = 4. * f * (1. - f);
    from.lerp(to, ease(f)) + vec2(spread, -18.) * lift
}

/// A single light pulse at impact, then two trailing outlines. The caller
/// draws the real stack above this only after a confirmed discard.
pub(super) fn burn(elapsed: f32, at: Vec2, sweep: f32) {
    let pulse = (elapsed / 0.34).clamp(0., 1.);
    if pulse < 1. {
        let color = Color { a: 1. - pulse, ..GOLD };
        let center = PILE + vec2(CW, CH) / 2.;
        let pad = 5. + 13. * ease(pulse);
        draw_rectangle_lines(PILE.x - pad, PILE.y - pad, CW + 2. * pad, CH + 2. * pad, 2.5, color);
        for i in 0..12 {
            let theta = i as f32 * std::f32::consts::TAU / 12.;
            let dir = vec2(theta.cos(), theta.sin());
            let start = center + dir * (53. + 28. * ease(pulse));
            let end = start + dir * (10. - 6. * pulse);
            draw_line(start.x, start.y, end.x, end.y, 2., color);
        }
    }
    for (lag, alpha) in [(0.12, 0.24), (0.06, 0.5)] {
        if sweep > lag {
            let x = PILE.x + (at.x - PILE.x) * ((sweep - lag) / sweep).powi(2);
            draw_rectangle_lines(x, at.y, CW, CH, 2., Color { a: alpha * (1. - sweep), ..GOLD });
        }
    }
}

/// Shared animation/input cutoff. Deal the large House tables within the
/// same window by shortening the stagger, not by jumping the last cards.
pub(super) const DEAL_DURATION: f64 = 0.76;
const FLIGHT_DURATION: f64 = 0.39;

fn deal_stagger(cards: usize) -> f64 {
    0.019_f64.min((DEAL_DURATION - FLIGHT_DURATION - 0.015) / cards.saturating_sub(1).max(1) as f64)
}

/// Keep Palace’s alternating seats and zone order in the target vector.
pub(super) fn deal_timeline(targets: &[Vec2]) -> Option<Deal<usize>> {
    Deal::staggered(
        MotionRect::new(STOCK.x, STOCK.y, CW, CH),
        targets.iter().enumerate().map(|(key, target)| DealTarget {
            key,
            destination: MotionRect::new(target.x, target.y, CW, CH),
        }),
        Duration::from_secs_f64(deal_stagger(targets.len())),
        Duration::from_secs_f64(FLIGHT_DURATION),
    ).ok()
}

/// The timeline never receives face information. Palace owns the reveal.
pub(super) fn deal_frame(frame: &DealFrame<'_, usize>, face: Option<Card>) -> (Vec2, Option<Card>, f32, bool) {
    let at = vec2(frame.rect.x, frame.rect.y);
    if frame.phase == DealPhase::Arrived { return (at, face, CW, true); }
    let f = frame.progress;
    let flip = if face.is_some() { ease((f - 0.48) / 0.45) } else { 0. };
    let width = CW * (1. - 2. * flip).abs();
    (at, if flip < 0.5 { None } else { face }, width, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use palace::{Rank, Suit};

    #[test]
    fn longest_run_fans_even_from_a_single_origin_and_closes_on_time() {
        let from = vec2(370., 107.);
        for i in 0..8 {
            assert_eq!(arc(from, PILE, 0., i, 7), from);
            assert!(arc(from, PILE, 1., i, 7).distance(PILE) < 0.001);
        }
        let left = arc(from, PILE, 0.5, 0, 7);
        let right = arc(from, PILE, 0.5, 7, 7);
        assert!(right.x - left.x > 65.);
    }

    #[test]
    fn deal_preserves_backs_and_finishes_inside_the_original_lock() {
        let face = Some(Card::new(Rank::Six, Suit::Hearts));
        assert_eq!(deal_stagger(18), 0.019);
        for size in 1..=8 {
            let cards = 6 * size;
            let plan = deal_timeline(&vec![PILE; cards]).unwrap();
            assert!(plan.duration().as_secs_f64() < DEAL_DURATION);
            for i in 0..cards {
                let frame = |elapsed: f64, face| {
                    let frame = plan.sample(Duration::from_secs_f64(elapsed), &card_table::SmoothStep).nth(i).unwrap();
                    assert_eq!(*frame.key, i);
                    deal_frame(&frame, face)
                };
                let start = i as f64 * deal_stagger(cards);
                assert_eq!(frame((start - 0.000001).max(0.0), face), (STOCK, None, CW, false));
                assert_eq!(frame(start + 0.34, None).1, None);
                assert_eq!(frame(start + 0.34, face).1, face);
                assert_eq!(frame(DEAL_DURATION - 0.01, face), (PILE, face, CW, true));
            }
        }
    }
}
