use card_table::{Easing, Flight, Rect};
use std::time::Duration;

struct Steps;
impl Easing for Steps {
    fn sample(&self, progress: f64) -> f64 {
        assert!(progress > 0.0 && progress < 1.0);
        0.25
    }
}

#[test]
fn downstream_easing_and_stagger_keep_exact_endpoints() {
    let source = Rect::new(0.0, 0.0, 100.0, 160.0);
    let target = Rect::new(100.0, 200.0, 40.0, 80.0);
    let at = Duration::from_millis;
    let early = Flight::new(source, target, at(0), at(100));
    let late = Flight::new(source, target, at(50), at(100));
    assert_eq!(late.sample_with(at(49), &Steps), source);
    assert_eq!(late.sample_with(at(50), &Steps), source);
    assert_eq!(early.sample(at(50)), Rect::new(50.0, 100.0, 70.0, 120.0));
    assert_eq!(
        late.sample_with(at(100), &Steps),
        Rect::new(25.0, 50.0, 85.0, 140.0)
    );
    assert_eq!(late.sample_with(at(150), &Steps), target);
    let no_motion = Flight::new(source, target, Duration::ZERO, Duration::ZERO);
    assert_eq!(no_motion.sample_with(Duration::ZERO, &Steps), target);
}

#[test]
fn custom_easing_cannot_leak_invalid_progress_into_geometry() {
    struct Custom(f64);
    impl Easing for Custom {
        fn sample(&self, _: f64) -> f64 {
            self.0
        }
    }
    let source = Rect::new(0.0, 0.0, 0.0, 0.0);
    let target = Rect::new(10.0, 10.0, 10.0, 10.0);
    let flight = Flight::new(source, target, Duration::ZERO, Duration::from_secs(2));
    assert_eq!(
        flight.sample_with(Duration::from_secs(1), &Custom(f64::NAN)),
        flight.sample(Duration::from_secs(1))
    );
    assert_eq!(
        flight.sample_with(Duration::from_secs(1), &Custom(2.0)),
        target
    );
    assert_eq!(
        flight.sample_with(Duration::from_secs(1), &Custom(-1.0)),
        source
    );
}

#[test]
fn dynamic_easing_presets_and_large_durations() {
    use card_table::{EaseOutCubic, SmoothStep};
    let from = Rect::new(0.0, 0.0, 0.0, 0.0);
    let to = Rect::new(8.0, 8.0, 8.0, 8.0);
    let flight = Flight::new(from, to, Duration::ZERO, Duration::MAX);
    let smooth: &dyn Easing = &SmoothStep;
    let out: &dyn Easing = &EaseOutCubic;
    assert_eq!(flight.sample_with(Duration::MAX / 2, smooth).x, 4.0);
    assert_eq!(flight.sample_with(Duration::MAX / 2, out).x, 7.0);
    assert_eq!(flight.sample_with(Duration::MAX, smooth), to);
    let delayed = Flight::new(from, to, Duration::MAX, Duration::ZERO);
    assert_eq!(delayed.sample(Duration::MAX), to);
}

#[test]
fn non_finite_scalar_inputs_have_defined_fallbacks() {
    use card_table::{ease_out_cubic, flight_progress, smoothstep};
    assert_eq!(flight_progress(f64::INFINITY, 1.0), 1.0);
    assert_eq!(flight_progress(f64::NEG_INFINITY, 1.0), 0.0);
    assert_eq!(flight_progress(f64::NAN, 1.0), 0.0);
    assert_eq!(flight_progress(1.0, f64::INFINITY), 0.0);
    assert_eq!(flight_progress(1.0, f64::NAN), 0.0);
    assert_eq!(smoothstep(f32::NAN), 0.0);
    assert_eq!(ease_out_cubic(f64::INFINITY), 1.0);
}
