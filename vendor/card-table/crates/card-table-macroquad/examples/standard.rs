use card_table_macroquad::{CardRenderer, CardSide, CardSprite, Rect, StandardFace, Suit};
use macroquad::prelude::{clear_background, get_time, next_frame, screen_dpi_scale, DARKGREEN};
#[macroquad::main("Card table: classic pack")]
async fn main() {
    let renderer = CardRenderer::standard().expect("embedded card atlas");
    let seven = StandardFace::new(Suit::Hearts, 7).expect("standard rank");
    let start = get_time();
    loop {
        let t = ((get_time() - start) % 4.) / 4.;
        let side = if t < 0.5 {
            CardSide::Back
        } else {
            CardSide::Front(seven)
        };
        let cards = [
            CardSprite::new(Rect::new(30., 50., 70., 98.), CardSide::Back),
            CardSprite::new(Rect::new(126., 50., 70., 98.), side)
                .with_width_scale((2. * t - 1.).abs() as f32),
        ];
        clear_background(DARKGREEN);
        renderer.draw_cards(&cards, screen_dpi_scale());
        next_frame().await;
    }
}
