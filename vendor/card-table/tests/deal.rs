use card_table::{Deal, DealError, DealPhase, DealTarget, Linear, Rect};
use std::time::Duration;

#[test]
fn shared_timeline_retains_order_and_per_card_phases() {
    let ms = Duration::from_millis;
    let stock = Rect::new(0.0, 0.0, 50.0, 70.0);
    let toward = |key, x| DealTarget {
        key,
        destination: Rect::new(x, 0.0, 50.0, 70.0),
    };
    // Opaque keys do not need to be sorted or carry a rank/suit.
    let deal = Deal::staggered(
        stock,
        [toward("two", 100.0), toward("one", 200.0)],
        ms(50),
        ms(100),
    )
    .unwrap();
    assert_eq!(deal.source(), stock);
    assert_eq!(deal.duration(), ms(150));
    assert_eq!(
        deal.sample(ms(49), &Linear)
            .map(|f| (*f.key, f.phase, f.rect.x))
            .collect::<Vec<_>>(),
        [
            ("two", DealPhase::InFlight, 49.0),
            ("one", DealPhase::Waiting, 0.0)
        ]
    );
    assert_eq!(
        deal.sample(ms(100), &Linear)
            .map(|f| (*f.key, f.phase, f.rect.x))
            .collect::<Vec<_>>(),
        [
            ("two", DealPhase::Arrived, 100.0),
            ("one", DealPhase::InFlight, 100.0)
        ]
    );
    assert!(deal
        .sample(ms(150), &Linear)
        .all(|f| f.phase == DealPhase::Arrived));
}

#[test]
fn reduced_motion_and_empty_deals_complete_at_zero() {
    let stock = Rect::new(0.0, 0.0, 50.0, 70.0);
    let target = DealTarget {
        key: 0,
        destination: Rect::new(100.0, 0.0, 50.0, 70.0),
    };
    let static_deal = Deal::staggered(stock, [target], Duration::ZERO, Duration::ZERO).unwrap();
    let f = static_deal.sample(Duration::ZERO, &Linear).next().unwrap();
    assert_eq!(f.phase, DealPhase::Arrived);
    assert_eq!(f.rect, target.destination);
    let empty = Deal::<u8>::staggered(stock, [], Duration::MAX, Duration::MAX).unwrap();
    assert_eq!(empty.duration(), Duration::ZERO);
    assert_eq!(empty.sample(Duration::MAX, &Linear).len(), 0);
}

#[test]
fn rejects_duplicate_keys_invalid_geometry_and_overflow() {
    let stock = Rect::new(0.0, 0.0, 50.0, 70.0);
    let card = DealTarget {
        key: 1,
        destination: stock,
    };
    let other_card = DealTarget {
        key: 2,
        destination: stock,
    };
    let invalid = DealTarget {
        key: 1,
        destination: Rect::new(0.0, 0.0, f32::NAN, 70.0),
    };
    assert_eq!(
        Deal::staggered(stock, [card, card], Duration::ZERO, Duration::ZERO).unwrap_err(),
        DealError::DuplicateKey
    );
    assert_eq!(
        Deal::staggered(stock, [invalid], Duration::ZERO, Duration::ZERO).unwrap_err(),
        DealError::InvalidRect
    );
    assert_eq!(
        Deal::staggered(
            stock,
            [card, other_card],
            Duration::MAX,
            Duration::from_nanos(1)
        )
        .unwrap_err(),
        DealError::TimingOverflow
    );
}
