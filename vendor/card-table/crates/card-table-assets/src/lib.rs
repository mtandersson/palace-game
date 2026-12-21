//! Independently selectable PNG faces and backs. No artwork is enabled by default.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(any(feature = "classic-faces", feature = "crown-back",))]
use card_table::atlas::{Atlas, AtlasRegion, AtlasSet};

#[cfg(feature = "classic-faces")]
/// CC0 Classic faces, in spades, hearts, clubs, diamonds and A–K order.
pub fn classic_faces() -> AtlasSet<'static, 52> {
    fn atlas(pngs: &'static [&'static [u8]], w: u16) -> Atlas<'static, 52> {
        let h = w * 7 / 5;
        Atlas {
            pngs,
            regions: std::array::from_fn(|i| {
                let t = i / 13 * 13 + (i + 12) % 13;
                AtlasRegion::new(
                    0,
                    (t % 8) as u16 * (w + 4) + 2,
                    (t / 8) as u16 * (h + 4) + 2,
                    w,
                    h,
                )
            }),
        }
    }
    AtlasSet {
        small: atlas(&[include_bytes!("../assets/classic-70.png")], 70),
        large: Some(atlas(&[include_bytes!("../assets/classic-200.png")], 200)),
        max_small_height: 132.,
    }
}

#[cfg(feature = "crown-back")]
fn back(small: &'static [&'static [u8]], large: &'static [&'static [u8]]) -> AtlasSet<'static, 1> {
    let tile = |pngs, w| Atlas {
        pngs,
        regions: [AtlasRegion::new(0, 2, 2, w, w * 7 / 5)],
    };
    AtlasSet {
        small: tile(small, 70),
        large: Some(tile(large, 200)),
        max_small_height: 132.,
    }
}

#[cfg(feature = "crown-back")]
/// Single CC0 Palace double-crown back. Contains no faces.
pub fn crown_back() -> AtlasSet<'static, 1> {
    back(
        &[include_bytes!("../assets/crown-70.png")],
        &[include_bytes!("../assets/crown-200.png")],
    )
}
