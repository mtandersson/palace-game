use crate::{Rect, RenderError};
use macroquad::prelude::{FilterMode, Image, ImageFormat, Texture2D};

/// One rectangular source region in a padded PNG atlas page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AtlasRegion {
    page: usize,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
}
impl AtlasRegion {
    /// Texture page and rectangle in texels.
    pub const fn new(page: usize, x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { page, x, y, w, h }
    }
    pub(crate) fn rect(self) -> Rect {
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
struct GpuAtlas<const N: usize> {
    pages: Vec<Texture2D>,
    regions: [AtlasRegion; N],
}
pub(crate) struct GpuArt<const N: usize> {
    small: GpuAtlas<N>,
    large: Option<GpuAtlas<N>>,
    cutoff: f32,
}
impl<const N: usize> Atlas<'_, N> {
    fn decode(&self) -> Result<Vec<Image>, RenderError> {
        let images = self
            .pngs
            .iter()
            .enumerate()
            .map(|(page, bytes)| {
                let size = |at: usize| {
                    bytes
                        .get(at..at + 4)
                        .and_then(|b| b.try_into().ok())
                        .map(u32::from_be_bytes)
                };
                if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                    || !size(16).is_some_and(|x| (1..=4096).contains(&x))
                    || !size(20).is_some_and(|y| (1..=4096).contains(&y))
                {
                    return Err(RenderError::InvalidPng { page });
                }
                Image::from_file_with_format(bytes, Some(ImageFormat::Png))
                    .map_err(|_| RenderError::InvalidPng { page })
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (index, r) in self.regions.iter().copied().enumerate() {
            if !images.get(r.page).is_some_and(|im| {
                r.w > 0
                    && r.h > 0
                    && usize::from(r.x) + usize::from(r.w) <= im.width()
                    && usize::from(r.y) + usize::from(r.h) <= im.height()
            }) {
                return Err(RenderError::InvalidRegion {
                    index,
                    page: r.page,
                });
            }
        }
        Ok(images)
    }
    fn upload(self, images: &[Image]) -> GpuAtlas<N> {
        let pages = images
            .iter()
            .map(|image| {
                let texture = Texture2D::from_image(image);
                texture.set_filter(FilterMode::Linear);
                texture
            })
            .collect();
        GpuAtlas {
            pages,
            regions: self.regions,
        }
    }
}
impl<const N: usize> GpuArt<N> {
    pub(crate) fn load(set: AtlasSet<'_, N>) -> Result<Self, RenderError> {
        if set.large.is_some() && (!set.max_small_height.is_finite() || set.max_small_height <= 0.)
        {
            return Err(RenderError::InvalidResolution);
        }
        let small = set.small.decode()?;
        let large = set.large.as_ref().map(Atlas::decode).transpose()?;
        Ok(Self {
            small: set.small.upload(&small),
            large: set
                .large
                .zip(large)
                .map(|(set, images)| set.upload(&images)),
            cutoff: set.max_small_height,
        })
    }
    pub(crate) fn texture(&self, index: usize, height: f32) -> (&Texture2D, AtlasRegion) {
        let atlas = if height > self.cutoff {
            self.large.as_ref().unwrap_or(&self.small)
        } else {
            &self.small
        };
        let r = atlas.regions[index];
        (&atlas.pages[r.page], r)
    }
}
const STANDARD_SMALL: &[&[u8]] = &[include_bytes!("../assets/cards-70.png")];
const STANDARD_LARGE: &[&[u8]] = &[include_bytes!("../assets/cards-200.png")];
const fn classic_tile(index: usize, width: u16) -> AtlasRegion {
    let h = width * 14 / 10;
    AtlasRegion::new(
        0,
        (index % 8) as u16 * (width + 4) + 2,
        (index / 8) as u16 * (h + 4) + 2,
        width,
        h,
    )
}
fn classic_atlas(pngs: &'static [&'static [u8]], width: u16) -> Atlas<'static, 53> {
    Atlas {
        pngs,
        regions: std::array::from_fn(|i| {
            classic_tile(
                if i == 52 {
                    52
                } else {
                    i / 13 * 13 + (i + 12) % 13
                },
                width,
            )
        }),
    }
}
pub(crate) fn classic() -> Result<GpuArt<53>, RenderError> {
    GpuArt::load(AtlasSet {
        small: classic_atlas(STANDARD_SMALL, 70),
        large: Some(classic_atlas(STANDARD_LARGE, 200)),
        max_small_height: 132.,
    })
}
pub(crate) const CLASSIC_BACK: usize = 52;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_atlases_decode_and_all_regions_fit_without_a_window() {
        for (pngs, w) in [(STANDARD_SMALL, 70), (STANDARD_LARGE, 200)] {
            let a = classic_atlas(pngs, w);
            let image = a.decode().unwrap().remove(0);
            let mut unique = std::collections::HashSet::new();
            for region in a.regions {
                let r = region.rect();
                let pixels = image
                    .sub_image(macroquad::prelude::Rect::new(r.x, r.y, r.w, r.h))
                    .bytes;
                assert!(pixels.chunks_exact(4).any(|p| p[3] > 0));
                assert!(unique.insert(pixels));
            }
            assert_eq!(a.regions[0], classic_tile(12, w));
            assert_eq!(a.regions[1], classic_tile(0, w));
            assert_eq!(a.regions[13], classic_tile(25, w));
            assert_eq!(a.regions[52], classic_tile(52, w));
        }
    }
    #[test]
    fn rejects_bad_images_and_missing_or_out_of_bounds_regions_before_upload() {
        assert!(matches!(
            Atlas {
                pngs: &[b"bad"],
                regions: [classic_tile(0, 70)]
            }
            .decode(),
            Err(RenderError::InvalidPng { page: 0 })
        ));
        for region in [
            AtlasRegion::new(1, 0, 0, 1, 1),
            AtlasRegion::new(0, 1, 1, 0, 1),
            AtlasRegion::new(0, 65535, 0, 2, 1),
        ] {
            assert!(matches!(
                Atlas {
                    pngs: STANDARD_SMALL,
                    regions: [region]
                }
                .decode(),
                Err(RenderError::InvalidRegion { index: 0, .. })
            ));
        }
    }
}
