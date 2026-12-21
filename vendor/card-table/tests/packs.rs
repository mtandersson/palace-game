//! Decode every selected catalog entry headlessly and check the actual pixels.
#[cfg(any(feature = "classic-faces", feature = "crown-back",))]
fn validate<const N: usize>(atlas: card_table::atlas::Atlas<'_, N>) {
    use macroquad::prelude::{Image, ImageFormat, Rect};
    let pages: Vec<_> = atlas
        .pngs
        .iter()
        .map(|bytes| Image::from_file_with_format(bytes, Some(ImageFormat::Png)).unwrap())
        .collect();
    let mut distinct = std::collections::HashSet::new();
    for r in atlas.regions {
        let img = &pages[r.page];
        assert!(r.w > 0 && r.h > 0 && r.x + r.w <= img.width && r.y + r.h <= img.height);
        let region = img.sub_image(Rect::new(r.x.into(), r.y.into(), r.w.into(), r.h.into()));
        assert!(region.bytes.chunks_exact(4).any(|p| p[3] != 0));
        assert!(distinct.insert(region.bytes));
    }
}
#[cfg(feature = "classic-faces")]
#[test]
fn classic_52_distinct_faces_no_back_slot() {
    let sets = card_table::assets::classic_faces();
    for (a, w) in [(sets.small, 70), (sets.large.unwrap(), 200)] {
        let h = w * 7 / 5;
        assert_eq!(
            a.regions[0],
            card_table::atlas::AtlasRegion::new(0, 4 * (w + 4) + 2, (h + 4) + 2, w, h)
        );
        let im = macroquad::prelude::Image::from_file_with_format(a.pngs[0], None).unwrap();
        for y in 6 * (h + 4)..im.height {
            for x in 4 * (w + 4)..im.width {
                assert_eq!(
                    im.get_image_data()[y as usize * im.width as usize + x as usize],
                    [0; 4]
                )
            }
        }
        validate(a);
    }
}
#[cfg(feature = "crown-back")]
fn back(set: card_table::atlas::AtlasSet<'_, 1>) {
    for (a, w) in [(set.small, 70u16), (set.large.unwrap(), 200)] {
        let im = macroquad::prelude::Image::from_file_with_format(a.pngs[0], None).unwrap();
        assert_eq!((im.width, im.height), (w + 4, w * 7 / 5 + 4));
        validate(a)
    }
}
#[cfg(feature = "crown-back")]
#[test]
fn crown_contains_only_one_card() {
    back(card_table::assets::crown_back())
}
