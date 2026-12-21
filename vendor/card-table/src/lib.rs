//! Deterministic, renderer-neutral geometry and card flight sampling.
//!
//! The game owns visible card identities, timing, layout, and game rules. A
//! flight represents only geometry: it never accepts or exposes a card face.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod atlas;
use std::time::Duration;

/// An axis-aligned rectangle in the caller's coordinate system.
///
/// Supply finite coordinates and nonnegative dimensions. The library does not
/// impose DPI units or an origin; use the same units for both endpoints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left coordinate.
    pub x: f32,
    /// Top coordinate.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// Construct a rectangle from its position and dimensions.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Interpolate between rectangles, retaining exact endpoints.
    ///
    /// Progress is clamped to 0–1. NaN is treated as zero.
    pub fn lerp_to(self, other: Self, progress: f32) -> Self {
        let p = unit(f64::from(progress)) as f32;
        if p == 0.0 {
            return self;
        }
        if p == 1.0 {
            return other;
        }
        let lerp = |a: f32, b: f32| {
            let delta = b - a;
            if delta.is_finite() {
                a + delta * p
            } else {
                a * (1.0 - p) + b * p
            }
        };
        Self::new(
            lerp(self.x, other.x),
            lerp(self.y, other.y),
            lerp(self.w, other.w),
            lerp(self.h, other.h),
        )
    }
}

fn unit(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Compute linear progress from elapsed time and duration in matching units.
///
/// Negative or NaN elapsed values produce zero. A nonpositive duration
/// completes immediately at nonnegative elapsed times. A NaN or infinite
/// duration is treated as an invalid animation and produces zero.
pub fn flight_progress(elapsed: f64, duration: f64) -> f64 {
    if elapsed.is_nan() || elapsed < 0.0 || !duration.is_finite() {
        return 0.0;
    }
    if duration <= 0.0 {
        1.0
    } else {
        unit(elapsed / duration)
    }
}

/// Low-level compatibility helper: cubic Hermite ease-in/out in single precision.
/// Prefer [`SmoothStep`] when sampling a [`Flight`].
pub fn smoothstep(progress: f32) -> f32 {
    let p = unit(f64::from(progress)) as f32;
    p * p * (3.0 - 2.0 * p)
}

/// Low-level compatibility helper: cubic ease-out at normalized progress.
/// Prefer [`EaseOutCubic`] when sampling a [`Flight`].
pub fn ease_out_cubic(progress: f64) -> f64 {
    1.0 - (1.0 - unit(progress)).powi(3)
}

/// An extendable easing curve for a single flight.
///
/// Input is strictly between 0 and 1 while the flight is in motion.
/// Return a normalized value; out-of-range values are clipped and a NaN
/// falls back to linear progress. Overshoot is deliberately unsupported: a
/// flight stays within the bounds defined by its endpoints. Use a pure function
/// for deterministic replay.
///
/// ```
/// use card_table::Easing;
/// struct Quadratic;
/// impl Easing for Quadratic {
///     fn sample(&self, progress: f64) -> f64 { progress * progress }
/// }
/// assert_eq!(Quadratic.sample(0.5), 0.25);
/// ```
pub trait Easing {
    /// Transform normalized time progress into normalized motion progress.
    fn sample(&self, progress: f64) -> f64;
}

/// A constant-speed easing curve.
#[derive(Clone, Copy, Debug, Default)]
pub struct Linear;

impl Easing for Linear {
    fn sample(&self, progress: f64) -> f64 {
        progress
    }
}

/// A cubic Hermite ease-in/out curve with a smooth start and stop.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothStep;

impl Easing for SmoothStep {
    fn sample(&self, progress: f64) -> f64 {
        let p = unit(progress);
        p * p * (3.0 - 2.0 * p)
    }
}

/// A cubic curve that moves quickly initially and eases to a stop.
#[derive(Clone, Copy, Debug, Default)]
pub struct EaseOutCubic;

impl Easing for EaseOutCubic {
    fn sample(&self, progress: f64) -> f64 {
        ease_out_cubic(progress)
    }
}

/// One card's delay and rect-to-rect flight, with no mutable playback state.
///
/// Use different delays to stagger a deal. A zero-duration flight switches to
/// its endpoint at its delay. Reduced-motion mode can set both to zero.
/// The caller controls ordering, cancellation, and when faces are revealed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    from: Rect,
    to: Rect,
    delay: Duration,
    duration: Duration,
}

impl Flight {
    /// Create a flight with explicit starting and final rectangles.
    pub const fn new(from: Rect, to: Rect, delay: Duration, duration: Duration) -> Self {
        Self {
            from,
            to,
            delay,
            duration,
        }
    }

    /// Sample a linear flight by its elapsed time since the timeline started.
    pub fn sample(self, elapsed: Duration) -> Rect {
        self.sample_with(elapsed, &Linear)
    }

    /// Sample with an easing extension. Endpoints bypass the easing curve.
    pub fn sample_with<E: Easing + ?Sized>(self, elapsed: Duration, easing: &E) -> Rect {
        let Some(active) = elapsed.checked_sub(self.delay) else {
            return self.from;
        };
        if active >= self.duration {
            return self.to;
        }
        if active.is_zero() {
            return self.from;
        }
        let p = active.as_secs_f64() / self.duration.as_secs_f64();
        // Nanosecond differences may round away for very large durations.
        if p >= 1.0 {
            return self.to;
        }
        let eased = easing.sample(p);
        self.from
            .lerp_to(self.to, if eased.is_nan() { p } else { eased } as f32)
    }
}

mod deal;
pub use deal::{Deal, DealError, DealFrame, DealPhase, DealTarget};

mod pile;
pub use pile::{Pile, PileSlot};

/// Optional built-in card fronts and backs, selected independently.
pub mod assets;
/// GPU painter for an existing Macroquad window.
#[cfg(feature = "macroquad")]
pub mod render;
