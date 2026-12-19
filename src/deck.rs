//! GPU-resident card art. The rule engine and card-counting knowledge never
//! enter this module. None always maps to the one shared, non-identifying back.
use macroquad::prelude::*;
use palace::Card;

const SMALL: &[u8] = include_bytes!("../assets/deck/cards-70.png");
const LARGE: &[u8] = include_bytes!("../assets/deck/cards-200.png");
const BACK: usize = Card::DECK_SIZE;

fn index(face: Option<Card>) -> usize {
    face.map_or(BACK, Card::deck_index)
}

// assets/deck/render.py packs eight columns with two transparent pixels
// around every tile, so linear filtering never samples another card.
fn source(index: usize, width: f32) -> Rect {
    let height = width * 1.4;
    Rect::new(
        (index % 8) as f32 * (width + 4.) + 2.,
        (index / 8) as f32 * (height + 4.) + 2.,
        width,
        height,
    )
}

pub struct Deck {
    small: Texture2D,
    large: Texture2D,
}

impl Deck {
    pub fn load() -> Self {
        let load = |bytes| {
            let texture = Texture2D::from_file_with_format(bytes, Some(ImageFormat::Png));
            texture.set_filter(FilterMode::Linear);
            texture
        };
        Self {
            small: load(SMALL),
            large: load(LARGE),
        }
    }

    pub fn draw(&self, rect: Rect, face: Option<Card>, bright: bool) {
        self.draw_top(rect, face, bright, 1.);
    }

    /// Draw only the top `portion` of the card into `rect`, where the corner
    /// index sits. `rect` holds just that part.
    pub fn draw_top(&self, rect: Rect, face: Option<Card>, bright: bool, portion: f32) {
        // Use the physical height, not width: a flipping card gets narrower.
        let scale = (screen_width() / super::W).min(screen_height() / super::H);
        let (texture, width) = if rect.h / portion * scale * screen_dpi_scale() <= 132. {
            (&self.small, 70.)
        } else {
            (&self.large, 200.)
        };
        draw_texture_ex(
            texture,
            rect.x,
            rect.y,
            if bright { WHITE } else { Color::new(0.86, 0.88, 0.85, 1.) },
            DrawTextureParams {
                source: Some({
                    let mut part = source(index(face), width);
                    part.h *= portion;
                    part
                }),
                dest_size: Some(vec2(rect.w, rect.h)),
                ..Default::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn palette_order_matches_the_engine_and_back_is_separate() {
        let mut tiles = HashSet::new();
        for (suit, name) in palace::Suit::ALL.into_iter().zip(["spades", "hearts", "clubs", "diamonds"]) {
            assert_eq!(suit.label(), name);
            for rank in palace::Rank::ALL {
                let i = index(Some(Card::new(rank, suit)));
                assert_eq!(i, tiles.len());
                assert!(tiles.insert(i));
            }
        }
        assert_eq!(index(None), 52);
        assert_eq!(index(None), tiles.len());
    }

    #[test]
    fn both_sheets_have_53_distinct_nonempty_tiles() {
        for (bytes, width) in [(SMALL, 70.), (LARGE, 200.)] {
            let atlas = Image::from_file_with_format(bytes, Some(ImageFormat::Png)).unwrap();
            let mut tiles = HashSet::new();
            for i in 0..=BACK {
                let r = source(i, width);
                assert!(r.x + r.w + 2. <= f32::from(atlas.width));
                assert!(r.y + r.h + 2. <= f32::from(atlas.height));
                let pixels = atlas.sub_image(r).bytes;
                assert!(pixels.chunks_exact(4).any(|p| p[3] == 255));
                assert!(tiles.insert(pixels), "duplicate tile {i}");
            }
        }
    }
}
