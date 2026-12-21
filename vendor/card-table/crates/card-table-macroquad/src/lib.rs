//! Draw already-projected card views in the host game's Macroquad window.
//!
//! The host owns the event loop, camera, layout, timing and reveal rules.
//! A backwards-facing sprite cannot contain an undisclosed face or game ID.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod art;
pub use art::{Atlas, AtlasRegion, AtlasSet};
pub use card_table::Rect;

use art::{GpuArt, CLASSIC_BACK};
use macroquad::prelude::{
    draw_rectangle, draw_texture_ex, vec2, Color, DrawTextureParams, Rect as QuadRect,
};
use std::fmt;

/// The four suits in a standard French-suited pack.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Suit {
    /// Spades.
    Spades,
    /// Hearts.
    Hearts,
    /// Clubs.
    Clubs,
    /// Diamonds.
    Diamonds,
}

/// An authorized face to draw, not the identity of a physical card.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct StandardFace {
    suit: Suit,
    rank: u8,
}

impl StandardFace {
    /// Number of distinct faces in a standard pack.
    pub const COUNT: usize = 52;

    /// Ace = 1, jack = 11, queen = 12, king = 13. Other ranks are rejected.
    pub const fn new(suit: Suit, rank: u8) -> Option<Self> {
        if rank >= 1 && rank <= 13 {
            Some(Self { suit, rank })
        } else {
            None
        }
    }

    /// Canonical region order: spades, hearts, clubs, diamonds; ace through king
    /// in each suit. The source texture pages need not have this order.
    pub const fn atlas_index(self) -> usize {
        let suit = match self.suit {
            Suit::Spades => 0,
            Suit::Hearts => 1,
            Suit::Clubs => 2,
            Suit::Diamonds => 3,
        };
        suit * 13 + (self.rank - 1) as usize
    }
}

/// The side that may appear in this frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardSide {
    /// The common non-identifying back, with no hidden face data.
    Back,
    /// An already authorized standard face.
    Front(StandardFace),
}

/// One card in board units. Order sprites back-to-front to draw a stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardSprite {
    bounds: Rect,
    side: CardSide,
    clip: Option<Rect>,
    width_scale: f32,
    dim: bool,
    highlight: bool,
}

impl CardSprite {
    /// Build a visible side at the card's full, unflipped rectangle.
    pub const fn new(bounds: Rect, side: CardSide) -> Self {
        Self {
            bounds,
            side,
            clip: None,
            width_scale: 1.,
            dim: false,
            highlight: false,
        }
    }

    /// Clip to this rectangle without distorting the remaining artwork.
    /// The edge, highlight and shadow are clipped too.
    pub const fn with_clip(mut self, clip: Rect) -> Self {
        self.clip = Some(clip);
        self
    }

    /// Squeeze horizontally around the card center for a flip. Values are
    /// clamped to 0–1 (non-finite yields 1). The caller picks the visible side.
    pub fn with_width_scale(mut self, scale: f32) -> Self {
        self.width_scale = if scale.is_finite() {
            scale.clamp(0., 1.)
        } else {
            1.
        };
        self
    }

    /// Visually de-emphasize the card.
    pub const fn dimmed(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    /// Show a selected-card outline.
    pub const fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlight = highlighted;
        self
    }
}

/// Straight RGBA color channels without a Macroquad type in the API.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);
impl Rgba {
    fn quad(self) -> Color {
        Color::from_rgba(self.0, self.1, self.2, self.3)
    }
}

/// Per-game styling, independent of atlas images.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    /// Card stock behind front artwork.
    pub front_paper: Rgba,
    /// Card stock behind back artwork.
    pub back_paper: Rgba,
    /// Border around the paper.
    pub edge: Rgba,
    /// Shadow below the border.
    pub shadow: Rgba,
    /// Tint applied to the selected card outline.
    pub highlight: Rgba,
    /// Overlay for de-emphasizing the card. Alpha controls strength.
    pub dim: Rgba,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            front_paper: Rgba(247, 244, 233, 255),
            back_paper: Rgba(162, 199, 186, 255),
            edge: Rgba(24, 35, 40, 255),
            shadow: Rgba(5, 14, 14, 112),
            highlight: Rgba(240, 197, 106, 255),
            dim: Rgba(13, 35, 30, 45),
        }
    }
}

/// An atlas could not be decoded or validated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RenderError {
    /// A page is not a supported PNG of 1–4096 pixels per side.
    InvalidPng {
        #[doc = "Zero-based page index."]
        page: usize,
    },
    /// Empty/out-of-bounds region or missing page.
    InvalidRegion {
        /// Zero-based region index.
        index: usize,
        /// Page selected by that region.
        page: usize,
    },
    /// A large atlas was provided without a finite positive cutoff.
    InvalidResolution,
}
impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPng { page } => write!(f, "cannot decode card-atlas PNG page {page}"),
            Self::InvalidRegion { index, page } => {
                write!(f, "card region {index} is invalid on page {page}")
            }
            Self::InvalidResolution => {
                f.write_str("card-atlas resolution cutoff must be finite and positive")
            }
        }
    }
}
impl std::error::Error for RenderError {}

/// Persistent texture cache for one application's selected fronts and back.
/// Create, draw and drop it in your active Macroquad window, on its render thread.
pub struct CardRenderer {
    classic: Option<GpuArt<53>>,
    fronts: Option<GpuArt<52>>,
    back: Option<GpuArt<1>>,
    palette: Palette,
}

impl CardRenderer {
    /// Load the bundled CC0 fallback pack without file I/O or downloads.
    pub fn standard() -> Result<Self, RenderError> {
        Self::with_art(None, None)
    }

    /// Supply custom faces, back, or both. Each `None` uses the bundled artwork
    /// for that side. The default face and back share the same GPU textures.
    pub fn with_art(
        faces: Option<AtlasSet<'_, 52>>,
        back: Option<AtlasSet<'_, 1>>,
    ) -> Result<Self, RenderError> {
        let classic = (faces.is_none() || back.is_none())
            .then(art::classic)
            .transpose()?;
        Ok(Self {
            classic,
            fronts: faces.map(GpuArt::load).transpose()?,
            back: back.map(GpuArt::load).transpose()?,
            palette: Palette::default(),
        })
    }

    /// Change edge, shade and paper colors without reloading artwork.
    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.palette = palette;
        self
    }

    /// Draw with the host's current camera and render target. Pass physical
    /// pixels per board unit, including DPI (non-positive/non-finite means 1).
    /// Does not present the frame, change the camera or read input.
    pub fn draw(&self, sprite: &CardSprite, physical_scale: f32) {
        let full = sprite.bounds;
        let w = full.w * sprite.width_scale;
        let outer = Rect::new(full.x + (full.w - w) * 0.5, full.y, w, full.h);
        if clip_rect(outer, sprite.clip).is_none() {
            return;
        }
        let scale = if physical_scale.is_finite() && physical_scale > 0. {
            physical_scale
        } else {
            1.
        };
        let height = full.h * scale;
        let unit = full.h / 98.;
        let p = self.palette;
        let clip = sprite.clip;
        let radius = (5.5 * unit).min(outer.w * 0.5);
        let shadow = Rect::new(outer.x + 1.6 * unit, outer.y + 3.2 * unit, outer.w, outer.h);
        rounded(shadow, radius, clip, p.shadow);
        if sprite.highlight {
            rounded(
                inset(outer, -2.0 * unit),
                radius + 1.5 * unit,
                clip,
                p.highlight,
            );
        }
        rounded(outer, radius, clip, p.edge);
        let interior = inset(outer, 1.4 * unit);
        let (paper, art) = match sprite.side {
            CardSide::Back => (
                p.back_paper,
                self.back
                    .as_ref()
                    .map(|a| a.texture(0, height))
                    .or_else(|| {
                        self.classic
                            .as_ref()
                            .map(|a| a.texture(CLASSIC_BACK, height))
                    }),
            ),
            CardSide::Front(face) => (
                p.front_paper,
                self.fronts
                    .as_ref()
                    .map(|a| a.texture(face.atlas_index(), height))
                    .or_else(|| {
                        self.classic
                            .as_ref()
                            .map(|a| a.texture(face.atlas_index(), height))
                    }),
            ),
        };
        rounded(interior, (radius - 1.4 * unit).max(0.), clip, paper);
        if let Some((texture, source)) = art {
            if let Some((dest, source)) = crop_art(interior, clip, source.rect()) {
                draw_texture_ex(
                    texture,
                    dest.x,
                    dest.y,
                    macroquad::prelude::WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(dest.w, dest.h)),
                        source: Some(QuadRect::new(source.x, source.y, source.w, source.h)),
                        ..Default::default()
                    },
                );
            }
        }
        if sprite.dim {
            rounded(outer, radius, clip, p.dim);
        }
    }

    /// Draw a frame of cards in back-to-front submission order.
    pub fn draw_cards(&self, cards: &[CardSprite], physical_scale: f32) {
        for card in cards {
            self.draw(card, physical_scale);
        }
    }
}

fn inset(r: Rect, amount: f32) -> Rect {
    Rect::new(
        r.x + amount,
        r.y + amount,
        r.w - amount * 2.,
        r.h - amount * 2.,
    )
}

fn edges(r: Rect) -> Option<(f64, f64)> {
    if !(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite())
        || r.w <= 0.
        || r.h <= 0.
    {
        return None;
    }
    let xmax = r.x as f64 + r.w as f64;
    let ymax = r.y as f64 + r.h as f64;
    (xmax <= f32::MAX as f64 && ymax <= f32::MAX as f64).then_some((xmax, ymax))
}
fn clip_rect(full: Rect, clip: Option<Rect>) -> Option<Rect> {
    let (right, bottom) = edges(full)?;
    let Some(clip) = clip else { return Some(full) };
    let (cl, cb) = edges(clip)?;
    let x = full.x.max(clip.x);
    let y = full.y.max(clip.y);
    let w = (right.min(cl) - x as f64) as f32;
    let h = (bottom.min(cb) - y as f64) as f32;
    (w > 0. && h > 0.).then_some(Rect::new(x, y, w, h))
}
fn crop_art(full: Rect, clip: Option<Rect>, source: Rect) -> Option<(Rect, Rect)> {
    let dest = clip_rect(full, clip)?;
    let u0 = (dest.x - full.x) / full.w;
    let v0 = (dest.y - full.y) / full.h;
    let u1 = (u0 + dest.w / full.w).min(1.);
    let v1 = (v0 + dest.h / full.h).min(1.);
    Some((
        dest,
        Rect::new(
            source.x + u0 * source.w,
            source.y + v0 * source.h,
            (u1 - u0) * source.w,
            (v1 - v0) * source.h,
        ),
    ))
}

// Strips preserve clipping without touching the host's global scissor.
fn rounded(r: Rect, radius: f32, clip: Option<Rect>, color: Rgba) {
    if clip_rect(r, clip).is_none() {
        return;
    }
    let paint = |r| {
        if let Some(g) = clip_rect(r, clip) {
            draw_rectangle(g.x, g.y, g.w, g.h, color.quad());
        }
    };
    let radius = radius.min(r.w * 0.5).min(r.h * 0.5);
    if radius < 0.3 {
        paint(r);
        return;
    }
    paint(Rect::new(r.x, r.y + radius, r.w, r.h - 2. * radius));
    let step = radius / 4.;
    for i in 0..4 {
        let from = step * i as f32;
        let to = step * (i + 1) as f32;
        let dy = radius - (from + to) * 0.5;
        let dx = radius - (radius * radius - dy * dy).max(0.).sqrt();
        paint(Rect::new(r.x + dx, r.y + from, r.w - 2. * dx, to - from));
        paint(Rect::new(
            r.x + dx,
            r.y + r.h - to,
            r.w - 2. * dx,
            to - from,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_indices_and_suit_rank_validation() {
        assert_eq!(
            StandardFace::new(Suit::Hearts, 7).unwrap().atlas_index(),
            19
        );
        assert_eq!(
            StandardFace::new(Suit::Diamonds, 13).unwrap().atlas_index(),
            51
        );
        assert!(StandardFace::new(Suit::Spades, 0).is_none());
        assert!(StandardFace::new(Suit::Clubs, 14).is_none());
    }
    #[test]
    fn clips_in_destination_and_source_without_shrinking_the_face() {
        let full = Rect::new(20., 30., 80., 120.);
        let source = Rect::new(700., 900., 200., 300.);
        let clip = Rect::new(40., 42., 100., 60.);
        assert_eq!(
            crop_art(full, Some(clip), source),
            Some((
                Rect::new(40., 42., 60., 60.),
                Rect::new(750., 930., 150., 150.)
            ))
        );
        assert_eq!(
            crop_art(full, Some(Rect::new(20., 150., 80., 100.)), source),
            None
        );
        assert_eq!(
            crop_art(full, Some(Rect::new(-1., -1., f32::NAN, 1.)), source),
            None
        );
    }
    #[test]
    fn hidden_view_preserves_only_side_and_presentation() {
        let sprite = CardSprite::new(Rect::new(0., 0., 70., 98.), CardSide::Back)
            .with_width_scale(0.5)
            .highlighted(true);
        assert_eq!(sprite.side, CardSide::Back);
        assert_eq!(sprite.width_scale, 0.5);
        assert!(sprite.highlight);
    }
}
