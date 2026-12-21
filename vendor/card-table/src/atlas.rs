//! Renderer-neutral descriptors for caller-provided, encoded texture pages.
use crate::Rect;

/// One rectangular source region in a padded PNG atlas page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AtlasRegion {
    /// Zero-based texture page.
    pub page: usize,
    /// Left coordinate in texels.
    pub x: u16,
    /// Top coordinate in texels.
    pub y: u16,
    /// Width in texels.
    pub w: u16,
    /// Height in texels.
    pub h: u16,
}
impl AtlasRegion {
    /// Texture page and rectangle in texels.
    pub const fn new(page: usize, x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { page, x, y, w, h }
    }
    /// Board-compatible rectangular coordinates in source texels.
    pub fn rect(self) -> Rect {
        Rect::new(self.x.into(), self.y.into(), self.w.into(), self.h.into())
    }
}

/// Encoded PNG pages and one source region per sprite. Pad tiles before packing.
pub struct Atlas<'a, const N: usize> {
    /// PNG bytes for each texture page.
    pub pngs: &'a [&'a [u8]],
    /// Source rectangles in face-key order, or the single back rectangle.
    pub regions: [AtlasRegion; N],
}
/// A normal-resolution atlas and optional high-resolution alternative.
pub struct AtlasSet<'a, const N: usize> {
    /// Always present; used below the cutoff.
    pub small: Atlas<'a, N>,
    /// Used above the cutoff when present.
    pub large: Option<Atlas<'a, N>>,
    /// Height threshold in physical pixels.
    pub max_small_height: f32,
}
