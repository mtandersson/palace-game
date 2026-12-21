//! Palace's observer-safe adapter to the common GPU card painter.
use card_table_macroquad::{
    Atlas, AtlasRegion, AtlasSet, CardRenderer, CardSide, CardSprite, Rect, StandardFace, Suit,
};
use macroquad::prelude::{screen_dpi_scale, screen_height, screen_width};
use palace::{Card, Rank, Suit as PalaceSuit};

const SMALL: &[&[u8]] = &[include_bytes!("../assets/deck/cards-70.png")];
const LARGE: &[&[u8]] = &[include_bytes!("../assets/deck/cards-200.png")];
const BACK: usize = Card::DECK_SIZE;

fn side(face: Option<Card>) -> CardSide {
    let Some(card) = face else {
        return CardSide::Back;
    };
    let suit = match card.suit {
        PalaceSuit::Spades => Suit::Spades,
        PalaceSuit::Hearts => Suit::Hearts,
        PalaceSuit::Clubs => Suit::Clubs,
        PalaceSuit::Diamonds => Suit::Diamonds,
    };
    let rank = if card.rank == Rank::Ace {
        1
    } else {
        u8::from(card.rank)
    };
    CardSide::Front(StandardFace::new(suit, rank).expect("Palace rank is a standard card"))
}

fn tile(index: usize, width: u16) -> (u16, u16, u16, u16) {
    let height = width * 7 / 5;
    let x = (index % 8) as u16 * (width + 4) + 2;
    let y = (index / 8) as u16 * (height + 4) + 2;
    (x, y, width, height)
}

fn palace_atlas<const N: usize>(indices: [usize; N]) -> AtlasSet<'static, N> {
    let atlas = |pngs, width| Atlas {
        pngs,
        regions: indices.map(|i| {
            let (x, y, w, h) = tile(i, width);
            AtlasRegion::new(0, x, y, w, h)
        }),
    };
    AtlasSet {
        small: atlas(SMALL, 70),
        large: Some(atlas(LARGE, 200)),
        max_small_height: 132.,
    }
}

fn front_indices() -> [usize; Card::DECK_SIZE] {
    let mut indices = [0; Card::DECK_SIZE];
    for card in Card::deck() {
        if let CardSide::Front(face) = side(Some(card)) {
            indices[face.atlas_index()] = card.deck_index();
        }
    }
    indices
}

fn physical_scale() -> f32 {
    (screen_width() / super::W).min(screen_height() / super::H) * screen_dpi_scale()
}

pub struct Deck(CardRenderer);

impl Deck {
    pub fn load() -> Self {
        let branded_front = std::env::args_os().any(|arg| arg == "--palace-fronts");
        let branded_back = std::env::args_os().any(|arg| arg == "--palace-back");
        let faces = branded_front.then(|| palace_atlas(front_indices()));
        let back = branded_back.then(|| palace_atlas([BACK]));
        Self(CardRenderer::with_art(faces, back).expect("bundled card artwork is valid"))
    }

    pub fn draw_card(
        &self,
        bounds: Rect,
        face: Option<Card>,
        width_scale: f32,
        emphasized: bool,
        marked: bool,
    ) {
        let sprite = CardSprite::new(bounds, side(face))
            .with_width_scale(width_scale)
            .dimmed(!emphasized && !marked)
            .highlighted(marked);
        self.0.draw(&sprite, physical_scale());
    }

    pub fn draw_top(&self, clip: Rect, face: Card) {
        let bounds = Rect::new(clip.x, clip.y, clip.w, clip.h * 2.);
        let sprite = CardSprite::new(bounds, side(Some(face))).with_clip(clip);
        self.0.draw(&sprite, physical_scale());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::prelude::{Image, ImageFormat, Rect as GpuRect};
    use std::collections::HashSet;

    #[test]
    fn face_mapping_preserves_atlas_order_and_separates_back() {
        assert!(matches!(side(None), CardSide::Back));
        for (i, group) in front_indices().chunks_exact(13).enumerate() {
            let first = i * 13;
            assert_eq!(group[0], first + 12);
            assert!(group[1..].iter().copied().eq(first..first + 12));
        }
    }

    #[test]
    fn both_crown_sheets_have_53_distinct_nonempty_tiles() {
        for (bytes, width) in [(SMALL[0], 70), (LARGE[0], 200)] {
            let atlas = Image::from_file_with_format(bytes, Some(ImageFormat::Png)).unwrap();
            let mut tiles = HashSet::new();
            for i in 0..=BACK {
                let (x, y, w, h) = tile(i, width);
                assert!(x + w + 2 <= atlas.width && y + h + 2 <= atlas.height);
                let pixels = atlas
                    .sub_image(GpuRect::new(x.into(), y.into(), w.into(), h.into()))
                    .bytes;
                assert!(pixels.chunks_exact(4).any(|p| p[3] == 255));
                assert!(tiles.insert(pixels), "duplicate tile {i}");
            }
        }
    }
}
