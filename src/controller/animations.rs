//! Every movement on the table and the order they run in. The engine resolves
//! a move at once; this shows its parts one after the other. The game never
//! depends on an animation, so all of them can be dropped at any time.
use crate::{ease, layout, motion};
use macroquad::prelude::{vec2, Vec2};
use palace::{Card, Zone};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Animations {
    pub(super) flight: Option<Flight>,
    pub(super) setup_swap: Option<SetupSwap>,
    pub(super) setup_returns: Vec<Flight>,
    pub(super) setup_open_moves: Vec<Flight>,
    pub(super) pile_clear: Option<PileClear>,
    /// The rules resolve a move atomically. Stage its actual draws, by seat,
    /// behind the play.
    pub(super) refills: VecDeque<(usize, Flight)>,
    /// What the table showed before the latest movement began.
    pub(super) before: CountingFrame,
}

impl Animations {
    pub(super) fn any(&self) -> bool {
        self.flight.is_some()
            || self.setup_swap.is_some()
            || !self.setup_returns.is_empty()
            || !self.setup_open_moves.is_empty()
            || self.pile_clear.is_some()
            || !self.refills.is_empty()
    }

    pub(super) fn flipping(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.flip)
    }

    /// Cards already in a seat's hand which have yet to be seen leaving the stock.
    pub(super) fn refills_for(&self, seat: usize) -> usize {
        self.refills.iter().filter(|(who, _)| *who == seat).count()
    }

    pub(super) fn moving_refill(&self) -> Option<&Flight> {
        (self.setup_open_moves.is_empty() && self.flight.is_none() && self.pile_clear.is_none())
            .then(|| self.refills.front().map(|(_, f)| f))
            .flatten()
    }

    /// Finish what has landed and start what waited for it. Returns whether
    /// cards just settled in a hand, which the computer pauses for.
    pub(super) fn advance(&mut self, now: f64) -> bool {
        let landed = |f: &Flight| now >= f.began + f.duration;
        let mut settled = false;
        let setup_moves_finished = !self.setup_open_moves.is_empty();
        if let Some(first) = self.setup_open_moves.first() {
            if !landed(first) {
                return settled;
            }
            self.setup_open_moves.clear();
        }
        if let Some(first) = self.setup_returns.first() {
            if !landed(first) {
                return settled;
            }
            self.setup_returns.clear();
            settled = true;
        }
        if let Some(swap) = &self.setup_swap {
            if now < swap.began + SetupSwap::DURATION {
                return settled;
            }
            self.setup_swap = None;
        }
        if let Some(f) = &self.flight {
            if !landed(f) {
                return settled;
            }
            self.flight = None;
            if let Some(clear) = &mut self.pile_clear {
                clear.began = now;
                return settled;
            }
        } else if let Some(clear) = &self.pile_clear {
            if now < clear.began + PileClear::DURATION {
                return settled;
            }
            self.pile_clear = None;
        } else if !setup_moves_finished {
            if let Some((_, f)) = self.refills.front() {
                if !landed(f) {
                    return settled;
                }
                self.refills.pop_front();
                settled |= self.refills.is_empty();
            }
        }
        // Start on a rendered frame rather than skipping a draw on a slow machine.
        if let Some((_, next)) = self.refills.front_mut() {
            next.began = now;
        }
        settled
    }
}

pub(super) struct Flight {
    pub(super) from: Vec2,
    pub(super) to: Vec2,
    pub(super) face: Option<Card>,
    pub(super) began: f64,
    pub(super) duration: f64,
    pub(super) flip: bool,
    pub(super) prior_pile: Option<(usize, Option<Card>)>,
    // Public leading cards. This flight itself always carries the actual top.
    pub(super) leading: Vec<(Vec2, Card)>,
    pub(super) pickup: Option<motion::Pickup>,
    pub(super) reveal_portion: f32,
}

impl Flight {
    pub(super) fn new(from: Vec2, to: Vec2, face: Option<Card>, began: f64, duration: f64) -> Self {
        Self { from, to, face, began, duration, flip: false, prior_pile: None, leading: Vec::new(), pickup: None, reveal_portion: 1. }
    }

    /// A face-up card moving between the hand and the board before the start.
    pub(super) fn setup(from: Vec2, to: Vec2, face: Card, began: f64) -> Self {
        Self::new(from, to, Some(face), began, 0.42)
    }

    pub(super) fn progress(&self, now: f64) -> f32 {
        cardkit::animation_progress(now - self.began, self.duration) as f32
    }

    pub(super) fn pickup_at(&self, now: f64) -> Option<(Vec2, &motion::Pickup)> {
        let pickup = self.pickup.as_ref()?;
        pickup.position(self.progress(now)).map(|at| (at, pickup))
    }

    pub(super) fn is_revealing(&self, now: f64) -> bool {
        self.flip && !motion::turn(self.progress(now) / self.reveal_portion).shows_face(true)
    }
}

#[derive(Default)]
pub(super) struct CountingFrame {
    // Information already visible before the engine applies an atomic action.
    pub(super) known_hand: Vec<Card>,
    pub(super) human_hand_size: usize,
    pub(super) opponent_hand_size: usize,
    // Pre-play public slots of cards left behind, in post-play display order.
    pub(super) remaining: Option<(Zone, Vec<Vec2>)>,
    pub(super) under_open: Vec<Vec2>,
}

/// A clear has no remaining engine pile. Retain only its count and public
/// top, wait for the landing, then sweep the whole stack out of play.
pub(super) struct PileClear {
    pub(super) count: usize,
    pub(super) top: Card,
    pub(super) began: f64,
}

impl PileClear {
    pub(super) const HOLD: f64 = 0.17;
    pub(super) const DURATION: f64 = 0.70;
}

pub(super) struct SetupSwap {
    pub(super) began: f64,
    pub(super) hand: usize,
    pub(super) open: usize,
    pub(super) outgoing: Card,
    pub(super) incoming: Card,
    pub(super) old_hand: Vec<Vec2>,
    pub(super) new_hand: Vec<Vec2>,
    pub(super) open_at: Vec2,
    pub(super) released_at: Option<Vec2>,
}

impl SetupSwap {
    pub(super) const DURATION: f64 = 0.45;

    pub(super) fn progress(&self, now: f64) -> f32 {
        cardkit::animation_progress(now - self.began, Self::DURATION) as f32
    }

    pub(super) fn hides(&self, who: usize, zone: Zone, index: usize) -> bool {
        who == 0 && ((zone == Zone::Hand && index == self.hand) || (zone == Zone::Open && index == self.open))
    }

    pub(super) fn hand_at(&self, index: usize, now: f64) -> Vec2 {
        self.old_hand[index].lerp(self.new_hand[index], ease(self.progress(now)))
    }

    pub(super) fn positions(&self, now: f64) -> (Vec2, Vec2) {
        let p = self.progress(now);
        // Opposite arcs make it possible to follow both faces at once.
        let turn = vec2(74. * (p * std::f32::consts::PI).sin(), 0.);
        let outgoing = match self.released_at {
            Some(at) => at.lerp(self.open_at, ease((p * 2.).min(1.))),
            None => (self.old_hand[self.hand] - vec2(0., layout::lift())).lerp(self.open_at, ease(p)) + turn,
        };
        (outgoing, self.open_at.lerp(self.new_hand[self.hand], ease(p)) - turn)
    }
}
