//! Where everything sits on the table. The wide layout keeps the fixed desktop
//! coordinates. The portrait layout is computed for phones held upright.
//!
//! Positions are always the top-left corner of a card. In portrait the cards
//! differ in size between rows, so a card's size follows from its height on
//! the screen. Flights between two rows then grow and shrink on their way.
use crate::{AUTOPLAY, CH, CLEARED, CLOSE, COUNTING, CW, FINISH, H, HELP, HOUSE, NEXT_GAME, PILE, PLAY, RESTART, STANDARD, STOCK, TAKE, W};
use macroquad::prelude::{vec2, Rect, Vec2};
use std::cell::Cell;

/// Portrait design width. Phones are 360 to 430 points wide.
pub const PW: f32 = 390.;
const MARGIN: f32 = 16.;
const HEADER: f32 = 48.;
const BAR: f32 = 54.;
const BOTTOM: f32 = 12.;
const MIN_HEIGHT: f32 = 560.;
/// Narrower than 4:5 switches to portrait. Keep web/index.html in step.
const PORTRAIT_ASPECT: f32 = 0.8;
/// A control that this layout does not show.
const NOWHERE: Rect = Rect::new(-10_000., -10_000., 0., 0.);

thread_local! {
    static CURRENT: Cell<Option<Portrait>> = const { Cell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portrait {
    pub h: f32,
    /// Shrinks the cards on short screens. 1 when everything fits.
    pub k: f32,
    /// Rows of five or more cards use the full width below their label.
    pub full_rows: bool,
    /// The opponent's hand, partly behind their table cards.
    pub opponent_hand: f32,
    pub opponent: f32,
    pub text: f32,
    pub middle: f32,
    pub own: f32,
    hand_area: f32,
    hand_cards: usize,
}

impl Portrait {
    fn new(h: f32, cards_per_row: usize, hand_cards: usize) -> Self {
        // Heights at full size: the visible part of the opponent's hand, two table rows, status text, stock and pile, hand.
        const PEEK: f32 = 64.;
        const THEIRS: f32 = 96. + BACKS;
        const YOURS: f32 = 80. + BACKS;
        const TEXT: f32 = 72.;
        const MIDDLE: f32 = 110.;
        const COUNTS: f32 = 22.;
        const HAND: f32 = 157.;
        let full_rows = cards_per_row > 4;
        let label = if full_rows { 22. } else { 0. };
        let room = h - HEADER - BAR - BOTTOM - 6. - label - TEXT - COUNTS;
        let units = PEEK + THEIRS + YOURS + MIDDLE + HAND;
        let k = (room / units).min(1.);
        let gap = (room - units * k) / 5.;
        let opponent_hand = HEADER + gap;
        let opponent = opponent_hand + PEEK * k;
        let text = opponent + THEIRS * k + gap;
        let middle = text + TEXT;
        let own = middle + MIDDLE * k + COUNTS + gap + label;
        let hand_area = own + YOURS * k + gap;
        Self { h, k, full_rows, opponent_hand, opponent, text, middle, own, hand_area, hand_cards }
    }

    fn hand_rows(count: usize) -> usize {
        match count {
            0..=7 => 1,
            8..=16 => 2,
            _ => 3,
        }
    }

    fn hand_width(&self, count: usize) -> f32 {
        self.k * [74., 64., 58.][Self::hand_rows(count) - 1]
    }

    fn hand_top(&self, count: usize) -> f32 {
        let single = if Self::hand_rows(count) == 1 { 20. * self.k } else { 0. };
        self.hand_area + LIFT + single
    }

    fn hand_row(&self, count: usize) -> Vec<Vec2> {
        let rows = Self::hand_rows(count);
        let per_row = count.div_ceil(rows);
        let width = self.hand_width(count);
        let down = self.k * [0., 56., 32.][rows - 1];
        // A shorter last row keeps the spacing of the full ones.
        let room = PW - 2. * MARGIN;
        let step = (width + 8.).min((room - width) / per_row.saturating_sub(1).max(1) as f32);
        (0..count)
            .map(|i| {
                let (line, column) = (i / per_row, i % per_row);
                let in_line = per_row.min(count - line * per_row);
                let left = (PW - width - step * (in_line - 1) as f32) / 2.;
                vec2(left + column as f32 * step, self.hand_top(count) + line as f32 * down)
            })
            .collect()
    }

    fn opponent_card(&self) -> f32 {
        64. * self.k
    }

    /// Card width per seat. The opponent's cards are the larger ones.
    fn table_width(&self, who: usize) -> f32 {
        [58., 70.][who] * self.k
    }

    fn middle_width(&self) -> f32 {
        80. * self.k
    }

    fn scale_at(&self, y: f32) -> f32 {
        let [yours, theirs] = [0, 1].map(|who| self.table_width(who) / CW);
        let stops = [
            (self.opponent_hand, self.opponent_card() / CW),
            (self.opponent, theirs),
            (self.opponent + BACKS * self.k, theirs),
            (self.middle, self.middle_width() / CW),
            (self.own, yours),
            (self.own + BACKS * self.k, yours),
            (self.hand_top(self.hand_cards) - LIFT, self.hand_width(self.hand_cards) / CW),
        ];
        if y <= stops[0].0 {
            return stops[0].1;
        }
        for pair in stops.windows(2) {
            let ((y0, a), (y1, b)) = (pair[0], pair[1]);
            if y <= y1 {
                return a + (b - a) * (y - y0) / (y1 - y0).max(1.);
            }
        }
        stops[6].1
    }

    pub fn menu(&self) -> Rect {
        Rect::new(PW - MARGIN - 36., 2., 44., 44.)
    }

    /// The main button, narrower when a second one stands beside it.
    pub fn primary(&self, beside: bool) -> Rect {
        let w = PW - 2. * MARGIN - if beside { 138. } else { 0. };
        Rect::new(MARGIN, self.h - BOTTOM - BAR, w, BAR)
    }

    pub fn secondary(&self) -> Rect {
        Rect::new(PW - MARGIN - 128., self.h - BOTTOM - BAR, 128., BAR)
    }

    /// Bottom sheet rows of equal height, listed from top to bottom.
    pub fn sheet_rows(&self, count: usize) -> Vec<Rect> {
        const ROW: f32 = 58.;
        let bottom = self.primary(false).y - 12.;
        (0..count).map(|i| Rect::new(20., bottom - (count - i) as f32 * ROW, PW - 40., ROW)).collect()
    }
}

/// How far a selected card is raised.
const LIFT: f32 = 14.;
/// How much of the face-down cards shows above the face-up ones.
const BACKS: f32 = 13.;

/// Choose the layout for the current screen, and the part of the table to show.
pub fn update(screen: Vec2, allow_portrait: bool, cards_per_row: usize, hand_cards: usize) -> Rect {
    let (sw, sh) = (screen.x.max(1.), screen.y.max(1.));
    let aspect = sw / sh;
    if allow_portrait && aspect < PORTRAIT_ASPECT {
        let h = (PW / aspect).max(MIN_HEIGHT);
        let w = h * aspect;
        CURRENT.set(Some(Portrait::new(h, cards_per_row, hand_cards)));
        return Rect::new((PW - w) / 2., 0., w, h);
    }
    CURRENT.set(None);
    let virtual_w = W.max(H * aspect);
    let virtual_h = H.max(W / aspect);
    Rect::new((W - virtual_w) / 2., (H - virtual_h) / 2., virtual_w, virtual_h)
}

pub fn portrait() -> Option<Portrait> {
    CURRENT.get()
}

/// Logical pixels per design unit.
pub fn zoom(screen: Vec2) -> f32 {
    match portrait() {
        Some(p) => (screen.x / PW).min(screen.y / p.h),
        None => (screen.x / W).min(screen.y / H),
    }
}

pub fn scale_at(y: f32) -> f32 {
    portrait().map_or(1., |p| p.scale_at(y))
}

pub fn lift() -> f32 {
    if portrait().is_some() {
        LIFT
    } else {
        8.
    }
}

pub fn stock() -> Vec2 {
    portrait().map_or(STOCK, |p| vec2(PW / 2. - 12. - p.middle_width(), p.middle))
}

pub fn pile() -> Vec2 {
    portrait().map_or(PILE, |p| vec2(PW / 2. + 12., p.middle))
}

/// Shared geometry of the face-up and face-down rows.
pub struct Board {
    pub center: f32,
    pub width: f32,
    pub step: f32,
    /// Offset of each extra card stacked on another.
    pub extra: f32,
    pub card: f32,
    /// Heights per seat, you first.
    pub open: [f32; 2],
    pub hidden: [f32; 2],
}

pub fn board(who: usize) -> Board {
    let Some(p) = portrait() else {
        return Board { center: 500., width: 610., step: 74., extra: 25., card: CW, open: [444., 214.], hidden: [435., 205.] };
    };
    let card = p.table_width(who);
    let (center, width) = if p.full_rows { (PW / 2., PW - 2. * MARGIN) } else { (247., 254.) };
    Board {
        center,
        width,
        step: card + 8.,
        extra: 20. * p.k,
        card,
        open: [p.own + BACKS * p.k, p.opponent + BACKS * p.k],
        hidden: [p.own, p.opponent],
    }
}

/// One line of cards, closer together when they would not fit otherwise.
pub fn row(card: f32, len: usize, center: f32, y: f32, max_width: f32, normal_step: f32) -> Vec<Vec2> {
    let step = if len > 1 { normal_step.min((max_width - card) / (len - 1) as f32) } else { 0. };
    let left = center - (card + len.saturating_sub(1) as f32 * step) / 2.;
    (0..len).map(|i| vec2(left + i as f32 * step, y)).collect()
}

/// Hand positions from left to right, top to bottom.
pub fn hand_row(who: usize, len: usize) -> Vec<Vec2> {
    match portrait() {
        Some(p) if who == 0 => p.hand_row(len),
        Some(p) => {
            let card = p.opponent_card();
            row(card, len, 247., p.opponent_hand, 254., card + 6.)
        }
        None => row(CW, len, 500., if who == 0 { 552. } else { 107. }, 718., 74.),
    }
}

/// An anonymous spot beside the opponent's hand.
pub fn dock() -> Vec2 {
    portrait().map_or(vec2(746., 107.), |p| vec2(PW - 4. - p.opponent_card(), p.opponent_hand))
}

/// The same kind of spot, right after the last card of the opponent's hand.
pub fn after_hand(last: Option<Vec2>) -> Vec2 {
    let last = last.unwrap_or_else(|| hand_row(1, 1)[0] + vec2(CW + 9., 0.));
    if portrait().is_some() {
        let next = vec2(last.x + CW * scale_at(last.y) + 9., last.y);
        next.min(dock())
    } else {
        last + vec2(CW + 17., 0.)
    }
}

/// Where a face-up card can be dropped to return to the hand.
pub fn return_area() -> Rect {
    portrait().map_or(Rect::new(133., 541., 734., 103.), |p| Rect::new(6., p.hand_area, PW - 12., p.primary(false).y - p.hand_area - 4.))
}

/// Fixed controls. Those missing from a layout can never be hit.
pub struct Ui {
    pub standard: Rect,
    pub house: Rect,
    pub autoplay: Rect,
    pub finish: Rect,
    pub counting: Rect,
    pub cleared: Rect,
    pub help: Rect,
    pub restart: Rect,
    pub next_game: Rect,
    pub play: Rect,
    pub take: Rect,
    pub close: Rect,
}

pub fn ui(has_take: bool) -> Ui {
    let Some(p) = portrait() else {
        return Ui {
            standard: STANDARD,
            house: HOUSE,
            autoplay: AUTOPLAY,
            finish: FINISH,
            counting: COUNTING,
            cleared: CLEARED,
            help: HELP,
            restart: RESTART,
            next_game: NEXT_GAME,
            play: PLAY,
            take: TAKE,
            close: CLOSE,
        };
    };
    Ui {
        standard: NOWHERE,
        house: NOWHERE,
        autoplay: NOWHERE,
        finish: p.primary(false),
        counting: NOWHERE,
        cleared: NOWHERE,
        help: NOWHERE,
        restart: NOWHERE,
        next_game: p.primary(false),
        play: p.primary(has_take),
        take: if has_take { p.secondary() } else { NOWHERE },
        // The rules cover the table. A tap anywhere returns to it.
        close: Rect::new(-PW, 0., 3. * PW, p.h),
    }
}

/// The card's rectangle on screen, for painting and hit testing alike.
pub fn card_rect(at: Vec2) -> Rect {
    let s = scale_at(at.y);
    Rect::new(at.x, at.y, CW * s, CH * s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONES: [(f32, f32); 6] = [(360., 560.), (375., 553.), (390., 664.), (390., 763.), (430., 850.), (768., 1024.)];

    fn inside(r: Rect, h: f32) {
        assert!(r.x >= 0. && r.x + r.w <= PW + 0.01, "{r:?}");
        assert!(r.y >= 0. && r.y + r.h <= h + 0.01, "{r:?}");
    }

    #[test]
    fn wide_screens_and_desktop_builds_keep_the_original_table() {
        assert_eq!(update(vec2(1000., 720.), true, 3, 3), Rect::new(0., 0., 1000., 720.));
        assert!(portrait().is_none());
        update(vec2(390., 844.), false, 3, 3);
        assert!(portrait().is_none());
        assert_eq!((stock(), pile(), scale_at(300.)), (STOCK, PILE, 1.));
    }

    #[test]
    fn portrait_rows_never_overlap_or_leave_the_screen() {
        for (w, h) in PHONES {
            for size in 1..=8 {
                for cards in [1, 3, 7, 8, 16, 17, 40] {
                    let scene = update(vec2(w, h), true, size, cards);
                    let p = portrait().unwrap();
                    assert!(scene.x <= 0. && scene.w >= PW - 0.01);
                    let b = board(1);
                    row(b.card, size, b.center, b.open[1], b.width, b.step).into_iter().for_each(|at| inside(card_rect(at), p.text));
                    let bottom = |y: f32| card_rect(vec2(0., y)).y + card_rect(vec2(0., y)).h;
                    assert!(bottom(b.open[1]) < p.text);
                    let theirs = hand_row(1, cards);
                    assert!(theirs[0].y >= HEADER);
                    // Enough of each card shows to read a known one's rank.
                    assert!(b.hidden[1] - theirs[0].y >= 25.);
                    theirs.into_iter().for_each(|at| inside(card_rect(at), p.text));
                    inside(card_rect(dock()), p.text);
                    assert!(p.middle - p.text > 55.);
                    assert!(bottom(p.middle) + 18. <= b.hidden[0]);
                    let hand = hand_row(0, cards);
                    assert!(bottom(b.open[0]) <= hand[0].y - lift() + 4.);
                    let b = board(0);
                    for at in row(b.card, size, b.center, b.open[0], b.width, b.step).into_iter().chain(hand) {
                        inside(card_rect(at), p.primary(true).y);
                    }
                    inside(p.primary(true), p.h);
                    inside(p.secondary(), p.h);
                    assert!(p.primary(true).x + p.primary(true).w < p.secondary().x);
                    inside(card_rect(stock()), p.h);
                    inside(card_rect(pile()), p.h);
                }
            }
        }
        CURRENT.set(None);
    }

    #[test]
    fn hand_cards_keep_a_finger_sized_strip_up_to_two_rows() {
        update(vec2(390., 763.), true, 3, 16);
        for count in 2..=16 {
            let hand = hand_row(0, count);
            for pair in hand.windows(2).filter(|p| p[0].y == p[1].y) {
                assert!(pair[1].x - pair[0].x >= 40.);
            }
        }
        CURRENT.set(None);
    }
}
