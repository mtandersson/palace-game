//! Native paint pass. All cards, legal controls and tooltip data are
//! projected before drawing. No access to the session, engine, or input.
use crate::controller::new_game::{size_rect, CANCEL, DEAL, PICK_HOUSE, PICK_STANDARD};
use crate::controller::view::{Frame, Marker, PileGroup, Ranks, Sweep, Tooltip};
use crate::controller::{Difficulty, NewGame};
use crate::{
    box_rect, ease, layout, motion, Deck, Fonts, AUTOPLAY, BELT, BG, CH, CLEARED, CLOSE, COUNTING, CW, FELT, GOLD, H, HELP, HOUSE, INK,
    IVORY, LINE, MINT, PAPER_DIM, PILE, PLAY, RESTART, STANDARD, STOCK, TAKE, W,
};
use macroquad::prelude::*;
use palace::{Card, DealSize, Rank, RuleSet, Suit};

pub(super) fn rounded(r: Rect, radius: f32, c: Color) {
    draw_rectangle(r.x + radius, r.y, r.w - 2. * radius, r.h, c);
    draw_rectangle(r.x, r.y + radius, r.w, r.h - 2. * radius, c);
    for x in [r.x + radius, r.x + r.w - radius] {
        for y in [r.y + radius, r.y + r.h - radius] {
            draw_circle(x, y, radius, c);
        }
    }
}

fn button(fonts: &Fonts, r: Rect, label: &str, m: Vec2, enabled: bool, primary: bool) {
    let c = if !enabled {
        BELT
    } else if primary {
        if r.contains(m) {
            IVORY
        } else if r == PLAY {
            GOLD
        } else {
            MINT
        }
    } else if r.contains(m) {
        LINE
    } else {
        FELT
    };
    rounded(r, 8., c);
    let tc = if enabled && primary {
        INK
    } else if enabled {
        IVORY
    } else {
        MINT
    };
    fonts.bold.label(label, 17).fit(r.w - 16.).center(r.x + r.w / 2., r.y + r.h / 2. + 6., tc);
}

// Decorative particles only. Actual cards use the illustrated deck.
pub(super) fn suit(s: Suit, p: Vec2, k: f32, c: Color) {
    let at = |x: f32, y: f32| p + vec2(x, y) * k;
    let tri = |a: (f32, f32), b: (f32, f32), d: (f32, f32)| {
        draw_triangle(at(a.0, a.1), at(b.0, b.1), at(d.0, d.1), c);
    };
    let dot = |x: f32, y: f32, r: f32| {
        let q = at(x, y);
        draw_circle(q.x, q.y, r * k, c);
    };
    match s {
        Suit::Spades => {
            tri((0., -11.), (-9., 0.), (9., 0.));
            dot(-4.3, 0.7, 5.);
            dot(4.3, 0.7, 5.);
            tri((0., 0.), (-4., 9.), (4., 9.));
        }
        Suit::Hearts => {
            dot(-4.4, -3.4, 5.2);
            dot(4.4, -3.4, 5.2);
            tri((-9., -0.5), (9., -0.5), (0., 10.));
        }
        Suit::Clubs => {
            dot(0., -5., 5.);
            dot(-4.7, 2., 4.7);
            dot(4.7, 2., 4.7);
            tri((0., 0.), (-4., 10.), (4., 10.));
        }
        Suit::Diamonds => {
            tri((0., -11.), (-8., 0.), (8., 0.));
            tri((0., 11.), (8., 0.), (-8., 0.));
        }
    }
}

fn card_surface(r: Rect, color: Color) {
    let radius = 6.0_f32.min(r.w / 3.);
    if r.w < 9. {
        rounded(r, radius, color);
        return;
    }
    // A real inset edge stays visible when the next hand card covers the
    // shadow. It uses the same outer rectangle as the click target.
    const EDGE: f32 = 1.5;
    rounded(r, radius, INK);
    rounded(Rect::new(r.x + EDGE, r.y + EDGE, r.w - 2. * EDGE, r.h - 2. * EDGE), (radius - EDGE).max(0.5), color);
}

pub(super) fn card(deck: &Deck, at: Vec2, value: Option<Card>, emphasized: bool, marked: bool, width: f32) {
    let width = width.max(3.);
    let s = layout::scale_at(at.y);
    let r = Rect::new(at.x + (CW - width) / 2. * s, at.y, width * s, CH * s);
    rounded(Rect::new(r.x + 2., r.y + 4., r.w, r.h), 6.0_f32.min(width / 3.), Color::new(0.02, 0.10, 0.07, 0.6));
    let bg = if value.is_some() {
        if emphasized || marked {
            IVORY
        } else {
            PAPER_DIM
        }
    } else if emphasized || marked {
        MINT
    } else {
        LINE
    };
    if marked && width > 10. {
        rounded(Rect::new(r.x - 3., r.y - 3., r.w + 6., r.h + 6.), 9., GOLD);
    }
    card_surface(r, bg);
    if width >= 9. {
        let inset = Rect::new(r.x + 1.5, r.y + 1.5, r.w - 3., r.h - 3.);
        deck.draw(inset, value, emphasized || marked);
    }
}

pub(super) fn placeholder(at: Vec2) {
    let r = box_rect(at);
    draw_rectangle_lines(r.x, r.y, r.w, r.h, 1., LINE);
    suit(Suit::Diamonds, r.center(), 0.7, LINE);
}

// Keep deep piles legible and away from the adjacent stock and count labels.
pub(super) fn pile_layers(count: usize) -> usize {
    count.saturating_sub(1).min(7)
}

pub(super) fn draw_pile(deck: &Deck, at: Vec2, count: usize, top: Card, width: f32, clearing: bool) {
    // All lower faces stay covered; the edge lines are physical depth, not
    // extra face-down cards. Build from the bottom up.
    let width = width.max(3.);
    let spread = width / CW;
    let s = layout::scale_at(at.y);
    for layer in (1..=pile_layers(count)).rev() {
        let n = layer as f32 * spread;
        let r = Rect::new(at.x + (CW - width) / 2. * s + n * 2.5, at.y + n * 1.15, width * s, CH * s);
        card_surface(r, if layer % 2 == 0 { PAPER_DIM } else { IVORY });
    }
    card(deck, at, Some(top), true, clearing, width);
}

pub(super) fn draw_sweep(deck: &Deck, sweep: &Sweep) {
    let p = sweep.progress;
    // Accelerate away to the right, with a little lift. The stack
    // travels entirely out of view instead of disappearing mid-table.
    let aspect = screen_width().max(1.) / screen_height().max(1.);
    let edge = match layout::portrait() {
        Some(p) => (layout::PW + layout::PW.max(p.h * aspect)) * 0.5,
        None => (W + W.max(H * aspect)) * 0.5,
    };
    let pile = layout::pile();
    let at = pile + vec2((edge + 16. - pile.x) * p * p, -31. * (p * std::f32::consts::PI).sin());
    motion::burn(sweep.elapsed, at, p);
    draw_pile(deck, at, sweep.count, sweep.top, CW, true);
}

pub(super) fn draw_outcome(seat: usize, t: f32) {
    let alpha = ease(t / 0.1) * ease((1. - t) / 0.23);
    if seat == 0 {
        crown(t, alpha);
    } else {
        seal(t, alpha);
    }
}

// A little gold crown rises, with a spray of miniature suit marks.
fn crown(t: f32, alpha: f32) {
    let pop = ease(t / 0.22);
    let (x, y) = layout::portrait().map_or((W / 2., 588.), |p| (layout::PW / 2., p.own + 200. * p.k));
    let center = vec2(x, y + 24. * (1. - pop) - 7. * (pop * std::f32::consts::PI).sin());
    let gold = Color { a: alpha, ..GOLD };
    let p = |x, y| center + vec2(x, y);
    let left = p(-22., 11.);
    let right = p(22., 11.);
    draw_triangle(left, right, p(0., -23.), gold);
    for side in [-1., 1.] {
        draw_triangle(p(side * 22., 11.), p(side * 29., -13.), p(0., 11.), gold);
        draw_circle(center.x + side * 29., center.y - 16., 3., gold);
        for i in 0..8 {
            let f = ((t - (i % 3) as f32 * 0.05) / 0.8).clamp(0., 1.);
            let spread = 1. - (1. - f).powi(2);
            let x = 33. + spread * (51. + i as f32 * 17.);
            let y = 12. - 4. * f * (1. - f) * (54. + ((i * 3) % 5) as f32 * 16.) + 28. * f;
            let color = [GOLD, MINT, IVORY][i % 3];
            let a = alpha * ease(f / 0.2) * ease((1. - f) / 0.4);
            suit(Suit::ALL[i % Suit::ALL.len()], p(side * x, y), 0.54, Color { a, ..color });
        }
    }
    draw_circle(center.x, center.y - 25., 3.5, gold);
    draw_line(left.x, left.y + 6., right.x, right.y + 6., 4., gold);
}

// A more measured, symmetric circuit of diamonds locks onto a spade.
fn seal(t: f32, alpha: f32) {
    let center = layout::portrait().map_or(vec2(W / 2., 150.), |p| vec2(layout::PW / 2., p.opponent + 46. * p.k));
    let mint = Color { a: alpha, ..MINT };
    let radius = 26. + 12. * (1. - ease(t / 0.32));
    draw_poly_lines(center.x, center.y, 4, radius, 0., 2., mint);
    suit(Suit::Spades, center, 1.16, mint);
    for side in [-1., 1.] {
        let end = 39. + 50. * ease(t / 0.4);
        draw_line(center.x + side * 39., center.y, center.x + side * end, center.y, 1.5, mint);
        for i in 0..3 {
            let f = ease((t - i as f32 * 0.09) / 0.28);
            let x = side * (153. + 18. * i as f32 - 51. * f);
            let a = alpha * f;
            suit(Suit::Diamonds, center + vec2(x, 0.), 0.65, Color { a, ..MINT });
        }
    }
}

fn who_tag(fonts: &Fonts, s: &str, x: f32, y: f32, active: bool) {
    draw_circle(x + 4., y - 5., 4., if active { GOLD } else { LINE });
    fonts.bold.label(s, 20).fit(111.).draw(x + 17., y, if active { IVORY } else { MINT });
}

pub(super) fn percent(p: f64) -> String {
    if p == 0. {
        "–".to_owned()
    } else {
        format!("{:.1}%", p * 100.)
    }
}

fn draw_count_tooltip(fonts: &Fonts, data: &Tooltip, m: Vec2) {
    let heading = data.heading.as_str();
    let explanation = data.explanation;
    let w = 316.;
    let h = 352.;
    let x = if m.x + w + 23. <= W { m.x + 14. } else { (m.x - w - 14.).max(8.) };
    let y = (m.y + 13.).clamp(8., H - h - 8.);
    let r = Rect::new(x, y, w, h);
    rounded(Rect::new(x + 2., y + 3., w, h), 10., BG);
    rounded(r, 10., BELT);
    fonts.bold.label(heading, 19).fit(w - 34.).draw(x + 17., y + 28., GOLD);
    fonts.regular.label(explanation, 14).fit(w - 34.).draw(x + 17., y + 50., MINT);
    fonts.bold.label("Rank", 13).draw(x + 17., y + 74., MINT);
    let at = x + w - 20.;
    let right = |value: &str, y: f32, size, color| {
        fonts.regular.label(value, size).right(at, y, color);
    };
    right(if matches!(data.ranks, Ranks::Counts(_)) { "Count" } else { "Chance" }, y + 74., 13, MINT);
    for value in Rank::ALL {
        let i = value.index();
        let row = y + 94. + i as f32 * 19.;
        if i % 2 == 0 {
            draw_rectangle(x + 10., row - 14., w - 20., 19., FELT);
        }
        fonts.bold.label(value.label(), 15).draw(x + 17., row, IVORY);
        match &data.ranks {
            Ranks::Counts(counts) => {
                let count = counts[i];
                right(&if count == 0 { "–".to_owned() } else { count.to_string() }, row, 15, IVORY);
            }
            Ranks::Chances(odds) => right(&percent(odds[i]), row, 15, GOLD),
        }
    }
}

/// The top half of a card at any width: enough to read its corner index.
pub(super) fn half_card(deck: &Deck, r: Rect, value: Card) {
    rounded(Rect::new(r.x + 1., r.y + 2., r.w, r.h), 4., Color::new(0.02, 0.10, 0.07, 0.6));
    card_surface(r, IVORY);
    deck.draw_top(Rect::new(r.x + 1., r.y + 1., r.w - 2., r.h - 1.5), Some(value), true, 0.5);
}

/// The current pile by move, top move first, beside the pointer and
/// opposite the count tooltip.
fn draw_pile_moves(fonts: &Fonts, deck: &Deck, groups: &[PileGroup], whole: bool, m: Vec2) {
    // Half of a 50-wide card (cards are 1.4 times as tall as wide).
    const MINI: Vec2 = vec2(50., 35.);
    const STEP: f32 = 27.; // Leaves each card's corner index visible.
    const ROW: f32 = 44.;
    let total: usize = groups.iter().map(|g| g.cards.len()).sum();
    let w = 360.;
    let fits = (((H - 16. - 62.) / ROW) as usize).max(1);
    let (shown, hidden) = if groups.len() > fits { (fits - 1, &groups[fits - 1..]) } else { (groups.len(), &groups[..0]) };
    let extra = if hidden.is_empty() { 0. } else { 26. };
    let h = 62. + shown as f32 * ROW + extra;
    let x = if m.x - w - 14. >= 8. { m.x - w - 14. } else { (m.x + 14.).min(W - w - 8.) };
    let y = (m.y - h / 2.).clamp(8., H - h - 8.);
    rounded(Rect::new(x + 2., y + 3., w, h), 10., BG);
    rounded(Rect::new(x, y, w, h), 10., BELT);
    let (title, subtitle) = if whole {
        (format!("In the pile ({total} card{})", if total == 1 { "" } else { "s" }), "Top move first")
    } else {
        ("Latest move".to_owned(), "Card counting shows the whole pile")
    };
    fonts.bold.label(&title, 19).draw(x + 17., y + 28., GOLD);
    fonts.regular.label(subtitle, 14).draw(x + 17., y + 48., MINT);
    for (i, group) in groups[..shown].iter().enumerate() {
        let top = y + 58. + i as f32 * ROW;
        if i % 2 == 0 {
            draw_rectangle(x + 10., top, w - 20., ROW - 2., FELT);
        }
        let color = match group.who {
            "You" => MINT,
            "Computer" => GOLD,
            _ => PAPER_DIM,
        };
        let (label, note) = if group.note.is_empty() { (top + 26., 0.) } else { (top + 18., top + 34.) };
        fonts.bold.label(group.who, 15).draw(x + 17., label, color);
        if !group.note.is_empty() {
            fonts.regular.label(group.note, 12).fit(80.).draw(x + 17., note, MINT);
        }
        // Bottom card first, so the top of the move lies rightmost and uppermost.
        let room = w - 120.;
        let step = if group.cards.len() > 1 { STEP.min((room - MINI.x) / (group.cards.len() - 1) as f32) } else { 0. };
        for (j, &value) in group.cards.iter().enumerate() {
            half_card(deck, Rect::new(x + 104. + j as f32 * step, top + 4., MINI.x, MINI.y), value);
        }
    }
    if !hidden.is_empty() {
        let cards: usize = hidden.iter().map(|g| g.cards.len()).sum();
        let text = format!("+ {} earlier moves ({cards} cards)", hidden.len());
        fonts.regular.label(&text, 14).draw(x + 17., y + h - 12., MINT);
    }
}

/// One line about each opponent, for the new game menu.
pub(super) fn opponent_detail(level: Difficulty, house: bool) -> &'static str {
    match level {
        Difficulty::Easy => "The original opponent.",
        Difficulty::Medium if !house && cfg!(target_arch = "wasm32") => "Easy opening, then Hard for hand cards.",
        Difficulty::Medium if !house => "Easy openings, Neural hand play and endgame table.",
        Difficulty::Medium => "Stronger opening setup and the previous Hard strategy.",
        Difficulty::Hard => "Stronger opening setup and a short search for tricky moves.",
        Difficulty::Neural if house => "Trained by self-play; beats Hard about 4 games in 5.",
        Difficulty::Neural => "Trained by self-play on Standard rules.",
    }
}

fn draw_new_game(fonts: &Fonts, config: NewGame, m: Vec2) {
    rounded(Rect::new(164., 104., 672., 514.), 22., LINE);
    rounded(Rect::new(166., 106., 668., 510.), 21., BELT);
    fonts.bold.label("PALACE", 37).draw(216., 171., IVORY);
    fonts.regular.label("Choose the rules and opponent before dealing.", 17).draw(218., 201., MINT);
    draw_rectangle(216., 218., 568., 1., LINE);

    fonts.bold.label("Rules", 17).draw(216., 259., IVORY);
    button(fonts, PICK_STANDARD, "Standard", m, true, config.rules == RuleSet::Standard);
    button(fonts, PICK_HOUSE, "House", m, true, config.rules == RuleSet::House);

    let house = config.rules == RuleSet::House;
    fonts.bold.label("Cards per row", 17).draw(216., 341., IVORY);
    if house {
        for size in DealSize::ALL {
            button(fonts, size_rect(size), &size.get().to_string(), m, true, size == config.house_size);
        }
    } else {
        fonts.regular.label("3 in Standard", 16).draw(394., 341., MINT);
    }

    fonts.bold.label("Opponent", 17).draw(216., 428., IVORY);
    for (level, rect) in config.opponent_buttons() {
        button(fonts, rect, level.labels(house).0, m, true, config.difficulty == level);
    }
    let detail = opponent_detail(config.difficulty, house);
    fonts.regular.label(detail, 16).fit(390.).draw(394., 469., MINT);

    draw_rectangle(216., 514., 568., 1., LINE);
    if config.can_cancel {
        button(fonts, CANCEL, "Cancel", m, true, false);
    }
    button(fonts, DEAL, "Deal cards", m, true, true);
}

pub(super) fn draw_table(fonts: &Fonts, deck: &Deck, felt: &Texture2D, t: &Frame<'_>) {
    let m = t.pointer;
    if let Some(config) = t.new_game {
        motion::draw_felt(felt);
        draw_new_game(fonts, config, m);
        return;
    }
    rounded(Rect::new(22., 14., 956., 53.), 14., BELT);
    fonts.bold.label("PALACE", 31).draw(39., 52., IVORY);
    let (_, opponent) = t.opponent.labels(t.house);
    fonts.regular.label(opponent, 14).fit(160.).draw(184., 47., MINT);
    let house = t.house;
    if t.can_set_rules {
        button(fonts, STANDARD, "Standard", m, true, !house);
        button(fonts, HOUSE, "House", m, true, house);
    } else if let Some(on) = t.controls.autoplay {
        fonts.bold.label("Standard", 16).center(391., 50., MINT);
        button(fonts, AUTOPLAY, if on { "Autoplay: On" } else { "Autoplay: Off" }, m, true, on);
    } else {
        fonts.bold.label(if house { "House rules" } else { "Standard rules" }, 16).center(460., 50., MINT);
    }
    button(fonts, COUNTING, if t.counting { "Card counting: On" } else { "Card counting: Off" }, m, true, t.counting);
    button(fonts, HELP, "Rules", m, true, false);
    button(fonts, RESTART, "New game", m, true, false);
    motion::draw_felt(felt);

    // Both seats label their face-up row, mirrored around the stock. That
    // row never starts left of x=195, so wide hands cannot cover the names.
    who_tag(fonts, "Computer", 62., 233., t.active == Some(1));
    who_tag(fonts, "You", 62., 463., t.active == Some(0));
    fonts.regular.label(&format!("{} in hand", t.hand_sizes[1]), 16).draw(80., 259., MINT);
    fonts.regular.label(&format!("{} in hand", t.hand_sizes[0]), 16).draw(80., 489., MINT);

    for c in &t.cards {
        let a = c.at;
        if c.highlight {
            rounded(Rect::new(a.x - 4., a.y - 4., CW + 8., CH + 8.), 9., MINT);
        }
        card(deck, a, c.face, c.emphasized, c.marked, CW);
        if let Some(marker) = &c.marker {
            let color = match marker {
                Marker::Available => GOLD,
                Marker::Focus => LINE,
            };
            draw_circle(a.x + CW - 10., a.y + 9., 3., color);
        }
    }
    let stock = t.stock;
    if stock == 0 {
        placeholder(STOCK);
    } else {
        if stock > 5 {
            card(deck, STOCK - vec2(4., 3.), None, false, false, CW);
        }
        let drawable = t.controls.stock;
        card(deck, STOCK, None, true, drawable && box_rect(STOCK).contains(m), CW);
        if drawable {
            draw_circle(STOCK.x + CW - 10., STOCK.y + 9., 3., GOLD);
        }
    }
    let (shown_count, shown_top) = t.pile;
    if let Some(top) = shown_top {
        draw_pile(deck, PILE, shown_count, top, CW, false);
    } else {
        placeholder(PILE);
    }
    fonts.regular.label(&format!("Stock · {}", stock), 14).center(STOCK.x + CW / 2., 413., MINT);
    let pile_label_count = t.pickup.map_or(shown_count, |(_, count, _)| count);
    fonts.regular.label(&format!("Pile · {}", pile_label_count), 14).center(PILE.x + CW / 2., 413., MINT);
    if t.counting && !t.help {
        fonts.regular.label("Known cards shown first", 13).fit(110.).draw(80., 279., MINT);
    }
    if let Some(n) = t.cleared {
        button(fonts, CLEARED, &format!("Cleared · {}", n), m, n > 0, false);
    }
    fonts.bold.label(t.heading, 27).draw(79., 348., if t.controls.mine || t.draw.is_some() { GOLD } else { IVORY });
    fonts.regular.label(t.stage, 17).draw(80., 375., MINT);
    if let Some(points) = t.endgame_score {
        let score = palace::hard_bot::EndgameScore::display_points(points);
        fonts.bold.label(&format!("Your endgame score · {score:.2} / 2"), 16).fit(330.).draw(80., 399., GOLD);
        fonts.regular.label("Scoring: 0 loss · 1 draw · 2 win", 13).fit(330.).draw(80., 418., MINT);
    }

    for f in &t.flights {
        card(deck, f.at, f.face, f.emphasized, f.marked, f.width);
    }
    if let Some((at, count, top)) = t.pickup {
        draw_pile(deck, at, count, top, CW, true);
    }
    if let Some(sweep) = &t.sweep {
        draw_sweep(deck, sweep);
    }

    if let Some(reason) = t.draw {
        rounded(Rect::new(34., 651., 934., 63.), 12., BELT);
        let explanation = match reason {
            palace::DrawReason::ThreefoldRepetition => "The same position occurred three times with the same player to move.",
            palace::DrawReason::NoFinishers => "Only twos, tens and aces remain. Neither player can finish on those cards.",
        };
        fonts.bold.label(explanation, 18).fit(680.).draw(50., 678., IVORY);
        fonts.regular.label("Choose New game or press Enter to set up another game.", 15).draw(50., 700., MINT);
        button(fonts, crate::NEXT_GAME, "New game", m, true, true);
    } else {
        let play = t.controls.play;
        button(fonts, PLAY, play.label, m, play.enabled, true);
        if let Some(take) = t.controls.take {
            button(fonts, TAKE, take.label, m, take.enabled, false);
        }
        let width = 570.;
        fonts.regular.label(t.message, 18).fit(width).draw(44., 682., IVORY);
        fonts.regular.label(t.hint, 14).fit(width).draw(44., 704., MINT);
    }
    if let Some((seat, progress)) = t.outcome {
        draw_outcome(seat, progress);
    }
    if let Some(drag) = &t.drag {
        if let Some(r) = drag.target_area {
            let color = if r.contains(m) { GOLD } else { MINT };
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 2., color);
        }
        for &(at, face) in &drag.cards {
            card(deck, at, face, true, true, CW);
        }
    } else {
        if let Some(data) = &t.tooltip {
            draw_count_tooltip(fonts, data, m);
        }
        if let Some((groups, whole)) = &t.pile_moves {
            draw_pile_moves(fonts, deck, groups, *whole, m);
        }
    }
    if t.help {
        draw_rectangle(-W, -H, 3. * W, 3. * H, Color::new(0.03, 0.08, 0.06, 0.82));
        rounded(Rect::new(181., 133., 638., 464.), 22., BELT);
        fonts
            .bold
            .label(if house { "How to play · House rules" } else { "How to play · Standard rules" }, 32)
            .fit(566.)
            .draw(216., 188., IVORY);
        for (i, line) in [
            "The first player to get rid of every card wins.",
            if house {
                "Auto draw collects pairs. Drag cards to stack or replace. Fill every slot to start."
            } else {
                "Swap your own cards first. Stacking a match on either side ends swaps."
            },
            "Click a card or drag it to the play pile. Right-click or Shift-click to mark cards.",
            "Click the last matching card or press Enter to play a group.",
            "Match or beat the pile’s top rank. Aces rank highest.",
            "Twos reset. Tens and four equal ranks clear the pile.",
            "Play your hand, then your face-up cards, then hidden cards.",
            if house {
                "You may take a nonempty pile or try the stock, even to open or after a clear."
            } else {
                "With no legal move, draw blind or take the pile."
            },
            "If a blind card cannot be played, take the pile.",
            if house {
                "No finish on 2, 10 or ace. A final blind one fails."
            } else {
                "Counting shows Standard endgame points when covered. Draws count as 1."
            },
            if house {
                "Straights: 3+ consecutive ranks from 2–9 or J–A. Any suit."
            } else {
                "Autoplay plays only when exactly one move is legal."
            },
            if house { "The lowest must play; the highest goes on top." } else { "" },
            "Empty stock: the same position three times is a draw.",
        ]
        .iter()
        .enumerate()
        {
            if !line.is_empty() {
                let step = 24.;
                fonts.regular.label(line, 19).fit(566.).draw(217., 225. + i as f32 * step, MINT);
            }
        }
        button(fonts, CLOSE, "Back", m, true, true);
    }
}
