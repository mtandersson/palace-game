use card_table::{Deal, DealTarget, Easing, Rect};
use std::time::Duration;

struct EaseIn;
impl Easing for EaseIn {
    fn sample(&self, progress: f64) -> f64 {
        progress * progress
    }
}

fn main() -> Result<(), card_table::DealError> {
    let source = Rect::new(0.0, 0.0, 70.0, 98.0);
    let targets = (0..3).map(|id| DealTarget {
        key: id,
        destination: Rect::new(90.0 * (id + 1) as f32, 0.0, 70.0, 98.0),
    });
    let deal = Deal::staggered(
        source,
        targets,
        Duration::from_millis(50),
        Duration::from_millis(200),
    )?;
    for millis in [0, 100, 200, 300] {
        let elapsed = Duration::from_millis(millis);
        let positions = deal
            .sample(elapsed, &EaseIn)
            .map(|card| (*card.key, card.phase, card.rect.x))
            .collect::<Vec<_>>();
        println!("{millis:>3} ms: {positions:?}");
    }
    Ok(())
}
