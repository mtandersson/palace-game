use card_table::{Pile, Rect};

#[test]
fn hit_testing_matches_clipped_draw_order() {
    let pile = Pile::fan(Rect::new(0.0, 0.0, 20.0, 30.0), (0.0, 8.0), 3).unwrap();
    let clip = Some(Rect::new(4.0, 5.0, 16.0, 22.0));
    let slots: Vec<_> = pile.slots(clip).collect();
    assert_eq!(
        slots.iter().map(|slot| slot.index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(slots[2].rect, Rect::new(0.0, 16.0, 20.0, 30.0));
    assert_eq!(slots[2].visible, Rect::new(4.0, 16.0, 16.0, 11.0));
    assert_eq!(pile.hit_test((10.0, 5.0), clip).unwrap().index, 0);
    assert_eq!(pile.hit_test((10.0, 9.0), clip).unwrap().index, 1);
    assert_eq!(pile.hit_test((10.0, 16.0), clip).unwrap().index, 2);
    assert!(pile.hit_test((3.0, 16.0), clip).is_none());
    assert!(pile.hit_test((10.0, 27.0), clip).is_none());
}

#[test]
fn reverse_fan_and_empty_piles() {
    let base = Rect::new(50.0, 0.0, 10.0, 10.0);
    let pile = Pile::fan(base, (-4.0, 0.0), 3).unwrap();
    assert_eq!(pile.hit_test((50.0, 0.0), None).unwrap().index, 2);
    assert_eq!(pile.hit_test((59.0, 0.0), None).unwrap().index, 0);
    assert!(Pile::fan(base, (0.0, 0.0), 0).unwrap().is_empty());
    assert!(Pile::fan(base, (f32::INFINITY, 0.0), 1).is_none());
    assert!(Pile::fan(base, (f32::MAX, 0.0), 3).is_none());
}

#[test]
fn clipping_roundoff_cannot_make_exact_edges_clickable() {
    let pile = Pile::fan(Rect::new(1e-9, 1e-9, 0.2, 0.2), (0.0, 0.0), 1).unwrap();
    let clip = Some(Rect::new(0.0, 0.0, 0.1, 0.1));
    assert!(pile.hit_test((0.05, 0.05), clip).is_some());
    assert!(pile.hit_test((0.1, 0.05), clip).is_none());
    assert!(pile.hit_test((0.05, 0.1), clip).is_none());
    assert!(pile.hit_test((f32::NAN, 0.05), clip).is_none());
}
