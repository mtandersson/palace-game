use crate::RenderError;
use macroquad::prelude::{FilterMode, Image, ImageFormat, Texture2D};

use card_table::atlas::{Atlas, AtlasRegion, AtlasSet};
struct GpuAtlas<const N: usize> {
    pages: Vec<Texture2D>,
    regions: [AtlasRegion; N],
}
pub(crate) struct GpuArt<const N: usize> {
    small: GpuAtlas<N>,
    large: Option<GpuAtlas<N>>,
    cutoff: f32,
}
trait UploadAtlas<const N: usize> {
    fn decode(&self) -> Result<Vec<Image>, RenderError>;
    fn upload(self, images: &[Image]) -> GpuAtlas<N>;
}
impl<const N: usize> UploadAtlas<N> for Atlas<'_, N> {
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_png_and_missing_page_never_get_uploaded() {
        let region = AtlasRegion::new(0, 0, 0, 1, 1);
        assert!(matches!(
            Atlas {
                pngs: &[b"bad"],
                regions: [region]
            }
            .decode(),
            Err(RenderError::InvalidPng { page: 0 })
        ));
        assert!(matches!(
            Atlas {
                pngs: &[],
                regions: [region]
            }
            .decode(),
            Err(RenderError::InvalidRegion { index: 0, page: 0 })
        ));
    }
    #[test]
    fn rejects_empty_and_outside_regions_before_upload() {
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 255,
            255, 255, 127, 0, 9, 251, 3, 253, 42, 134, 227, 138, 0, 0, 0, 0, 73, 69, 78, 68, 174,
            66, 96, 130,
        ];
        for region in [
            AtlasRegion::new(0, 0, 0, 0, 1),
            AtlasRegion::new(0, 1, 1, 2, 2),
        ] {
            assert!(matches!(
                Atlas {
                    pngs: &[PNG],
                    regions: [region]
                }
                .decode(),
                Err(RenderError::InvalidRegion { index: 0, page: 0 })
            ));
        }
    }
}
