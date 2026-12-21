use card_table::{Easing, Flight, Rect};
use std::time::Duration;

struct EaseIn;
impl Easing for EaseIn {
    fn sample(&self, progress: f64) -> f64 {
        progress * progress
    }
}

fn main() {
    let stock = Rect::new(0.0, 0.0, 70.0, 98.0);
    let cards = (0..3)
        .map(|i| {
            Flight::new(
                stock,
                Rect::new(90.0 * (i + 1) as f32, 0.0, 70.0, 98.0),
                Duration::from_millis(50 * i),
                Duration::from_millis(200),
            )
        })
        .collect::<Vec<_>>();
    for millis in [0, 100, 200, 300] {
        let elapsed = Duration::from_millis(millis);
        let x = cards
            .iter()
            .map(|card| card.sample_with(elapsed, &EaseIn).x)
            .collect::<Vec<_>>();
        println!("{millis:>3} ms: {x:?}");
    }
}
