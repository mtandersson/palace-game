use crate::Rect;

/// An ordered stack of card rectangles, independent of graphics and card faces.
///
/// Card zero is at the bottom. The same geometry drives drawing and picking,
/// so a covered or clipped part of a card is never independently clickable.
/// Positive and negative fan steps are supported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pile {
    base: Rect,
    step: (f32, f32),
    count: usize,
}

/// One card's position in a stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PileSlot {
    /// Index from the bottom of the pile.
    pub index: usize,
    /// Full rectangle, used to map the artwork.
    pub rect: Rect,
    /// Visible rectangle, used to clip drawing without scaling the artwork.
    pub visible: Rect,
}

impl Pile {
    /// Place a stack by stepping each successive card from the bottom card.
    ///
    /// Returns `None` if coordinates are non-finite, dimensions are not
    /// positive, or the last card would exceed the coordinate range.
    /// A zero-length stack is valid, and produces no draw or hit targets.
    pub fn fan(base: Rect, step: (f32, f32), count: usize) -> Option<Self> {
        if edges(base).is_none() || !step.0.is_finite() || !step.1.is_finite() {
            return None;
        }
        let pile = Self { base, step, count };
        if count != 0 {
            edges(pile.rect_at(count - 1)?)?;
        }
        Some(pile)
    }

    /// The number of cards, including completely clipped cards.
    pub const fn len(self) -> usize {
        self.count
    }

    /// Whether this pile contains no cards.
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }

    /// Get the full rectangle for a card, before clipping.
    pub fn rect_at(self, index: usize) -> Option<Rect> {
        if index >= self.count {
            return None;
        }
        let x = f64::from(self.base.x) + f64::from(self.step.0) * index as f64;
        let y = f64::from(self.base.y) + f64::from(self.step.1) * index as f64;
        Some(Rect::new(x as f32, y as f32, self.base.w, self.base.h))
    }

    /// Enumerate drawable slots bottom to top, dropping fully clipped slots.
    ///
    /// Pass no clip to draw the entire pile. An invalid clip produces no slots.
    pub fn slots(self, clip: Option<Rect>) -> impl DoubleEndedIterator<Item = PileSlot> {
        (0..self.count).filter_map(move |index| {
            let rect = self.rect_at(index)?;
            let visible = match clip {
                Some(clip) => intersect(rect, clip)?,
                None => rect,
            };
            Some(PileSlot {
                index,
                rect,
                visible,
            })
        })
    }

    /// Find the topmost visible card under a point using half-open bounds.
    pub fn hit_test(self, point: (f32, f32), clip: Option<Rect>) -> Option<PileSlot> {
        if clip.is_some_and(|clip| !contains(clip, point)) {
            return None;
        }
        self.slots(clip)
            .rev()
            .find(|slot| contains(slot.rect, point))
    }
}

fn contains(rect: Rect, point: (f32, f32)) -> bool {
    let (x, y) = (f64::from(point.0), f64::from(point.1));
    edges(rect).is_some_and(|(right, bottom)| {
        x >= f64::from(rect.x) && x < right && y >= f64::from(rect.y) && y < bottom
    })
}

fn edges(rect: Rect) -> Option<(f64, f64)> {
    if ![rect.x, rect.y, rect.w, rect.h]
        .into_iter()
        .all(f32::is_finite)
        || rect.w <= 0.0
        || rect.h <= 0.0
    {
        return None;
    }
    let right = f64::from(rect.x) + f64::from(rect.w);
    let bottom = f64::from(rect.y) + f64::from(rect.h);
    (right <= f64::from(f32::MAX) && bottom <= f64::from(f32::MAX)).then_some((right, bottom))
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (ar, ab) = edges(a)?;
    let (br, bb) = edges(b)?;
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let w = (ar.min(br) - f64::from(x)) as f32;
    let h = (ab.min(bb) - f64::from(y)) as f32;
    (w > 0.0 && h > 0.0).then_some(Rect::new(x, y, w, h))
}
