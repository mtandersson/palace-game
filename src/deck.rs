//! Palace's observer-safe adapter to the common GPU card painter.
use cardkit::render::{CardRenderer, CardSide, CardSprite, Rect, StandardFace, Suit};
use macroquad::prelude::{screen_dpi_scale, screen_height, screen_width};
use palace::{Card, Rank, Suit as PalaceSuit};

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
    let rank = if card.rank == Rank::Ace { 1 } else { u8::from(card.rank) };
    CardSide::Front(StandardFace::new(suit, rank).expect("Palace rank is a standard card"))
}

fn physical_scale() -> f32 {
    crate::layout::zoom(macroquad::prelude::vec2(screen_width(), screen_height())) * screen_dpi_scale()
}

pub struct Deck(CardRenderer);

impl Deck {
    pub fn load() -> Self {
        Self(
            CardRenderer::with_art(cardkit::assets::classic_faces(), cardkit::assets::crown_back()).expect("bundled card artwork is valid"),
        )
    }

    pub fn draw(&self, rect: macroquad::prelude::Rect, face: Option<Card>, bright: bool) {
        self.draw_top(rect, face, bright, 1.);
    }

    /// Draw only the top `portion` of the card into `rect`, where the corner
    /// index sits. `rect` holds just that part.
    pub fn draw_top(&self, rect: macroquad::prelude::Rect, face: Option<Card>, bright: bool, portion: f32) {
        let bounds = Rect::new(rect.x, rect.y, rect.w, rect.h / portion);
        let sprite = CardSprite::new(bounds, side(face)).with_framing(cardkit::render::CardFraming::ArtworkOnly).dimmed(!bright);
        let sprite = if portion < 1. { sprite.with_clip(Rect::new(rect.x, rect.y, rect.w, rect.h)) } else { sprite };
        self.0.draw(&sprite, physical_scale());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_public_cards_map_to_distinct_faces_and_unknown_remains_a_back() {
        let mut ids = std::collections::BTreeSet::new();
        assert_eq!(side(None), CardSide::Back);
        for card in Card::deck() {
            let CardSide::Front(face) = side(Some(card)) else { panic!("visible Palace card") };
            assert!(ids.insert(face.atlas_index()));
            let tile = card.deck_index();
            assert_eq!(face.atlas_index(), tile / 13 * 13 + (tile % 13 + 1) % 13);
        }
        assert_eq!(ids.len(), 52);
    }
}
