use crate::{Easing, Flight, Rect};
use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;
use std::time::Duration;

/// An opaque per-card identifier and the rectangle where that card lands.
///
/// Supply a distinct key for each physical card instance, not a rank or suit.
/// Keep face and authorization to reveal it in the application.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DealTarget<K> {
    /// Caller-owned, face-free identifier.
    pub key: K,
    /// Card position and size after landing.
    pub destination: Rect,
}

/// When an individual card is relative to the deal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DealPhase {
    /// The card remains at the source stack.
    Waiting,
    /// The card is in transit.
    InFlight,
    /// The card has reached its destination.
    Arrived,
}

/// Per-card presentation state sampled at an instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DealFrame<'a, K> {
    /// Caller-owned, face-free identifier.
    pub key: &'a K,
    /// Rectangle at the sampled instant.
    pub rect: Rect,
    /// Lifecycle phase, independent of the selected easing.
    pub phase: DealPhase,
    /// Linear time progress before easing: zero while waiting, one after arrival.
    pub progress: f32,
}

/// Why a deal could not be constructed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DealError {
    /// The source or a destination was nonfinite or had a negative dimension.
    InvalidRect,
    /// Two deal targets used the same card instance key.
    DuplicateKey,
    /// A target's start or finish could not fit in a duration.
    TimingOverflow,
}

impl fmt::Display for DealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRect => "invalid deal rectangle",
            Self::DuplicateKey => "duplicate card instance key",
            Self::TimingOverflow => "deal timeline exceeds maximum duration",
        })
    }
}

impl std::error::Error for DealError {}

#[derive(Clone, Debug)]
struct Entry<K> {
    key: K,
    start: Duration,
    finish: Duration,
    flight: Flight,
}

/// Ordered choreography from one source stack to any number of destinations.
///
/// Construct once for a deal; sampling needs no allocations or internal clock.
/// The game decides how to render waiting cards and when to reveal faces.
#[derive(Clone, Debug)]
pub struct Deal<K> {
    source: Rect,
    entries: Vec<Entry<K>>,
    duration: Duration,
}

impl<K: Eq + Hash> Deal<K> {
    /// Start the first card at zero, and advance each start by `stagger`.
    ///
    /// A zero-length flight arrives at its start instant. For reduced motion,
    /// set both timing inputs to zero. An empty deal finishes immediately.
    /// Input order is retained for overlapping flights and deterministic paints.
    pub fn staggered(
        source: Rect,
        targets: impl IntoIterator<Item = DealTarget<K>>,
        stagger: Duration,
        duration: Duration,
    ) -> Result<Self, DealError> {
        fn valid(r: Rect) -> bool {
            [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) && r.w >= 0.0 && r.h >= 0.0
        }

        if !valid(source) {
            return Err(DealError::InvalidRect);
        }
        let mut entries = Vec::new();
        let mut finish = Duration::ZERO;
        let mut start = Duration::ZERO;
        for target in targets {
            if !valid(target.destination) {
                return Err(DealError::InvalidRect);
            }
            if !entries.is_empty() {
                start = start
                    .checked_add(stagger)
                    .ok_or(DealError::TimingOverflow)?;
            }
            finish = start
                .checked_add(duration)
                .ok_or(DealError::TimingOverflow)?;
            entries.push(Entry {
                key: target.key,
                start,
                finish,
                flight: Flight::new(source, target.destination, start, duration),
            });
        }
        let mut seen = HashSet::with_capacity(entries.len());
        if entries.iter().any(|entry| !seen.insert(&entry.key)) {
            return Err(DealError::DuplicateKey);
        }
        Ok(Self {
            source,
            entries,
            duration: finish,
        })
    }
}

impl<K> Deal<K> {
    /// The stack anchor used by all flights.
    pub const fn source(&self) -> Rect {
        self.source
    }

    /// The elapsed time at which every card has arrived.
    pub const fn duration(&self) -> Duration {
        self.duration
    }

    /// Sample every card in the original order, including waiting and arrived cards.
    ///
    /// A renderer can draw its stock once and use only in-flight and arrived frames
    /// as individual cards; waiting frames share the source stack rectangle.
    pub fn sample<'a, E: Easing + ?Sized>(
        &'a self,
        elapsed: Duration,
        easing: &'a E,
    ) -> impl ExactSizeIterator<Item = DealFrame<'a, K>> + 'a {
        self.entries.iter().map(move |entry| DealFrame {
            progress: if elapsed < entry.start {
                0.0
            } else if elapsed >= entry.finish {
                1.0
            } else {
                ((elapsed - entry.start).as_secs_f64() / (entry.finish - entry.start).as_secs_f64())
                    as f32
            },
            key: &entry.key,
            rect: entry.flight.sample_with(elapsed, easing),
            phase: if elapsed < entry.start {
                DealPhase::Waiting
            } else if elapsed >= entry.finish {
                DealPhase::Arrived
            } else {
                DealPhase::InFlight
            },
        })
    }
}
