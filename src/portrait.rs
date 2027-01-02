//! Paint pass for phones held upright. It draws the same frame as render.rs.
use crate::controller::new_game::{size_rect, slots};
use crate::controller::sheet::{MenuRow, NEW_GAME};
use crate::controller::view::{Frame, PileCounts, PileGroup, Ranks, SheetView, Tooltip};
use crate::controller::NewGame;
use crate::layout::{self, Portrait, PW};
use crate::render::{card, draw_outcome, draw_pile, draw_sweep, half_card, opponent_detail, percent, placeholder, rounded};
use crate::rules_text;
use crate::typography::Face;
use crate::{box_rect, Deck, Fonts, BELT, CW, FELT, GOLD, INK, IVORY, LINE, MINT, PAPER_DIM};
use macroquad::prelude::*;
use palace::{Card, DealSize, DrawReason, Rank, RuleSet};

/// Unselected choices, one step lighter than the panel behind them.
const CHOICE: Color = Color::from_rgba(28, 74, 63, 255);

fn wrap(face: &Face, text: &str, size: u16, width: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("starts with one line");
        let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if line.is_empty() || face.label(&longer, size).width() <= width {
            *line = longer;
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

/// Darken a card. One convex shape, because overlaps would show through.
fn shade(r: Rect) {
    const RADIUS: f32 = 6.;
    let color = Color::new(0.03, 0.1, 0.08, 0.36);
    let corners = [(r.x + r.w, r.y + r.h, 0.), (r.x, r.y + r.h, 90.), (r.x, r.y, 180.), (r.x + r.w, r.y, 270.)];
    let edge: Vec<Vec2> = corners
        .iter()
        .flat_map(|&(x, y, start)| {
            let inner = vec2(if x > r.x { x - RADIUS } else { x + RADIUS }, if y > r.y { y - RADIUS } else { y + RADIUS });
            [0., 30., 60., 90.].map(|turn: f32| inner + Vec2::from_angle((start + turn).to_radians()) * RADIUS)
        })
        .collect();
    for pair in edge[1..].windows(2) {
        draw_triangle(edge[0], pair[0], pair[1], color);
    }
}

fn button(fonts: &Fonts, r: Rect, label: &str, fill: Color, ink: Color) {
    rounded(r, 12., fill);
    fonts.bold.label(label, 17).fit(r.w - 16.).center(r.x + r.w / 2., r.y + r.h / 2. + 6., ink);
}

/// A quieter button: an outline on the given background.
fn outline(fonts: &Fonts, r: Rect, label: &str, behind: Color, ink: Color) {
    rounded(r, 12., LINE);
    rounded(Rect::new(r.x + 1.5, r.y + 1.5, r.w - 3., r.h - 3.), 10.5, behind);
    fonts.bold.label(label, 16).fit(r.w - 16.).center(r.x + r.w / 2., r.y + r.h / 2. + 6., ink);
}

/// Names what a tap on the card does.
fn tag(fonts: &Fonts, card: Rect, text: &str) {
    let label = fonts.bold.label(text, 13).fit(card.w - 8.);
    let r = Rect::new(card.x + 2., card.y + card.h / 2. - 11., card.w - 4., 22.);
    rounded(r, 11., if text == "Stack" { GOLD } else { MINT });
    label.center(r.x + r.w / 2., r.y + 16., INK);
}

fn who(fonts: &Fonts, p: Portrait, name: &str, count: usize, y: f32, active: bool) {
    let color = if active { GOLD } else { IVORY };
    let hand = format!("{count} in hand");
    if p.full_rows && y == p.opponent {
        // Beside their hand, which fills the space above the row.
        fonts.bold.label(name, 16).draw(16., y - 22., color);
        fonts.regular.label(&hand, 14).draw(16., y - 5., MINT);
    } else if p.full_rows {
        fonts.bold.label(name, 16).draw(16., y - 7., color);
        fonts.regular.label(&hand, 14).right(PW - 16., y - 7., MINT);
    } else {
        fonts.bold.label(name, 16).draw(16., y + 44. * p.k, color);
        fonts.regular.label(&hand, 14).draw(16., y + 44. * p.k + 21., MINT);
    }
}

pub(super) fn draw_table(fonts: &Fonts, deck: &Deck, p: Portrait, t: &Frame<'_>) {
    if let Some(config) = t.new_game {
        draw_new_game(fonts, p, config);
        return;
    }
    fonts.bold.label("PALACE", 20).draw(16., 31., IVORY);
    let rules = if t.house { "House" } else { "Standard" };
    fonts.regular.label(&format!("{rules} · {}", t.opponent.labels(t.house).0), 14).draw(102., 31., MINT);
    let menu = p.menu().center();
    for dy in [-6., 0., 6.] {
        draw_line(menu.x - 9., menu.y + dy, menu.x + 9., menu.y + dy, 2., IVORY);
    }

    who(fonts, p, "Computer", t.hand_sizes[1], p.opponent, t.active == Some(1));
    who(fonts, p, "You", t.hand_sizes[0], p.own, t.active == Some(0));
    draw_status(fonts, p, t);

    for c in &t.cards {
        if c.highlight && !c.marked {
            let r = box_rect(c.at);
            rounded(Rect::new(r.x - 3., r.y - 3., r.w + 6., r.h + 6.), 9., MINT);
        }
        card(deck, c.at, c.face, c.emphasized, c.marked, CW);
        if c.face.is_some() && !c.emphasized && !c.marked {
            shade(box_rect(c.at));
        }
        if let Some(offer) = c.offer {
            tag(fonts, box_rect(c.at), offer);
        }
    }
    draw_middle(fonts, deck, t);
    for f in &t.flights {
        card(deck, f.at, f.face, f.emphasized, f.marked, f.width);
    }
    if let Some((at, count, top)) = t.pickup {
        draw_pile(deck, at, count, top, CW, true);
    }
    if let Some(sweep) = &t.sweep {
        draw_sweep(deck, sweep);
    }

    if let Some(finish) = t.controls.finish.filter(|b| b.label.starts_with("Stop")) {
        button(fonts, p.primary(false), finish.label, GOLD, INK);
    } else {
        let play = &t.controls.play;
        let over = t.play_label.as_deref() == Some(NEW_GAME);
        let take = t.controls.take.as_ref().filter(|_| !over);
        let (fill, ink) = if play.enabled || over { (GOLD, INK) } else { (BELT, MINT) };
        button(fonts, p.primary(take.is_some()), t.play_label.as_deref().unwrap_or(play.label), fill, ink);
        if let Some(take) = take {
            outline(fonts, p.secondary(), take.label, FELT, if take.enabled { IVORY } else { Color::from_rgba(155, 188, 171, 255) });
        }
    }

    if let Some((seat, progress)) = t.outcome {
        draw_outcome(seat, progress);
    }
    if let Some(drag) = &t.drag {
        if let Some(r) = drag.target_area {
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 3., if r.contains(t.pointer) { GOLD } else { MINT });
        }
        for &(at, face) in &drag.cards {
            card(deck, at, face, true, true, CW);
        }
    }
    match &t.sheet {
        Some(SheetView::Menu { rows }) => draw_menu(fonts, p, rows),
        Some(SheetView::Pile { groups, counts }) => draw_pile_sheet(fonts, deck, p, groups, counts.as_ref()),
        Some(SheetView::Odds { odds, known_hand, draw }) => draw_odds_sheet(fonts, deck, p, odds.as_ref(), known_hand, *draw),
        None if t.help => draw_rules(fonts, p, t.house),
        None => {}
    }
}

fn draw_status(fonts: &Fonts, p: Portrait, t: &Frame<'_>) {
    let gold = t.controls.mine || t.draw.is_some();
    fonts.bold.label(t.heading, 22).center(PW / 2., p.text + 24., if gold { GOLD } else { IVORY });
    let score = t.endgame_score.map(|points| {
        let score = palace::hard_bot::EndgameScore::display_points(points);
        format!("Your endgame score · {score:.2} / 2")
    });
    let message = match t.draw {
        Some(DrawReason::ThreefoldRepetition) => "The same position occurred three times.",
        Some(DrawReason::NoFinishers) => "Only twos, tens and aces remain, so neither can finish.",
        None => t.message,
    };
    let space = if score.is_some() { 1 } else { 2 };
    let mut size = 15;
    let mut lines = wrap(&fonts.regular, message, size, PW - 32.);
    while lines.len() > space && size > 12 {
        size -= 1;
        lines = wrap(&fonts.regular, message, size, PW - 32.);
    }
    // Keep a very long message on the last line rather than over the cards.
    if lines.len() > space {
        let rest = lines.split_off(space - 1).join(" ");
        lines.push(rest);
    }
    for (i, line) in lines.iter().enumerate() {
        fonts.regular.label(line, size).fit(PW - 32.).center(PW / 2., p.text + 44. + i as f32 * 18., IVORY);
    }
    if let Some(score) = score {
        fonts.bold.label(&score, 14).center(PW / 2., p.text + 62., GOLD);
    }
}

fn draw_middle(fonts: &Fonts, deck: &Deck, t: &Frame<'_>) {
    let (stock, pile) = (layout::stock(), layout::pile());
    if t.stock == 0 {
        placeholder(stock);
    } else {
        // A ring shows that a tap on the stock is allowed.
        crate::render::draw_stock(deck, stock, t.stock, t.controls.stock);
    }
    let (count, top) = t.pile;
    match top {
        Some(top) => draw_pile(deck, pile, count, top, CW, false),
        None => placeholder(pile),
    }
    let count = t.pickup.map_or(count, |(_, count, _)| count);
    let chance = t.draw_chance.map_or(String::new(), |chance| format!(" · {:.0}%", chance * 100.));
    for (at, label) in [(stock, format!("Stock {}{chance}", t.stock)), (pile, format!("Pile {count}"))] {
        let r = box_rect(at);
        fonts.regular.label(&label, 14).center(r.x + r.w / 2., r.y + r.h + 21., MINT);
    }
}

/// Dim the table and raise a panel from the bottom edge.
fn panel(p: Portrait, top: f32) {
    draw_rectangle(-PW, 0., 3. * PW, p.h, Color::new(0.02, 0.07, 0.06, 0.66));
    rounded(Rect::new(0., top, PW, p.h - top + 30.), 20., BELT);
}

fn draw_menu(fonts: &Fonts, p: Portrait, rows: &[(MenuRow, Option<bool>)]) {
    let rects = p.sheet_rows(rows.len());
    panel(p, rects[0].y - 14.);
    for (&(row, on), r) in rows.iter().zip(rects) {
        let (title, detail) = match row {
            MenuRow::Autoplay => ("Autoplay", "Plays your only legal move"),
            MenuRow::Finish => ("Finish the game for me", "Best available computer player"),
            MenuRow::Counting => ("Card counting", "Tap the pile, stock or their cards for odds"),
            MenuRow::Rules => ("Rules", "How to play"),
            MenuRow::Storage => ("Offline play", "Saved files and endgame tables"),
        };
        fonts.bold.label(title, 17).draw(r.x, r.y + 25., IVORY);
        fonts.regular.label(detail, 14).draw(r.x, r.y + 45., MINT);
        if let Some(on) = on {
            let track = Rect::new(r.x + r.w - 52., r.y + 13., 52., 32.);
            rounded(track, 16., if on { GOLD } else { LINE });
            draw_circle(track.x + if on { 36. } else { 16. }, track.y + 16., 12., if on { INK } else { IVORY });
        }
    }
    button(fonts, p.primary(false), NEW_GAME, MINT, INK);
}

fn cards_in_line(deck: &Deck, cards: &[Card], x: f32, y: f32) {
    const SIZE: Vec2 = vec2(50., 35.);
    let room = PW - 20. - x;
    let step = if cards.len() > 1 { 27_f32.min((room - SIZE.x) / (cards.len() - 1) as f32) } else { 0. };
    for (i, &value) in cards.iter().enumerate() {
        half_card(deck, Rect::new(x + i as f32 * step, y, SIZE.x, SIZE.y), value);
    }
}

fn draw_pile_sheet(fonts: &Fonts, deck: &Deck, p: Portrait, groups: &[PileGroup], counts: Option<&PileCounts>) {
    const ROW: f32 = 44.;
    let known = counts.map(|c| c.known_hand.as_slice()).unwrap_or_default();
    let below = if counts.is_some() { GRID } else { 0. } + if known.is_empty() { 0. } else { ROW + 6. };
    let back = p.primary(false);
    let fits = (((back.y - below - 110.) / ROW) as usize).clamp(1, 6);
    // Older moves share the last line once there are too many.
    let (shown, earlier) = if groups.len() > fits { groups.split_at(fits - 1) } else { (groups, &groups[..0]) };
    let lines = shown.len() + usize::from(!earlier.is_empty());
    let top = back.y - 14. - below - lines as f32 * ROW - 46.;
    panel(p, top);
    let title = match (counts, groups) {
        (None, _) => "Latest move",
        (_, []) => "The pile is empty",
        _ => "Pile, latest first",
    };
    fonts.bold.label(title, 20).draw(20., top + 32., IVORY);
    let mut y = top + 46.;
    for group in shown {
        let raised = if group.note.is_empty() { 0. } else { 8. };
        fonts.bold.label(group.who, 15).draw(20., y + 24. - raised, MINT);
        fonts.regular.label(group.note, 12).draw(20., y + 32., MINT);
        cards_in_line(deck, &group.cards, 118., y);
        y += ROW;
    }
    if !earlier.is_empty() {
        let cards: Vec<_> = earlier.iter().rev().flat_map(|g| g.cards.iter().copied()).collect();
        fonts.bold.label("Earlier", 15).draw(20., y + 24., PAPER_DIM);
        cards_in_line(deck, &cards, 118., y);
        y += ROW;
    }
    if !known.is_empty() {
        fonts.bold.label("In their hand", 14).fit(92.).draw(20., y + 27., GOLD);
        cards_in_line(deck, known, 118., y + 3.);
        y += ROW + 6.;
    }
    if let Some(PileCounts { unseen, cleared, .. }) = counts {
        let any_cleared = cleared.iter().any(|&n| n > 0);
        fonts.bold.label(if any_cleared { "Not seen yet / cleared" } else { "Not seen yet" }, 16).draw(20., y + 20., IVORY);
        rank_grid(fonts, y + 30., |i| {
            let text = if any_cleared { format!("{} / {}", unseen[i], cleared[i]) } else { unseen[i].to_string() };
            (text, unseen[i] > 0)
        });
    }
    outline(fonts, back, "Back to game", BELT, IVORY);
}

/// Height of a rank grid with its heading.
const GRID: f32 = 136.;

/// One box per rank with a value, dimmed for ranks that cannot turn up.
fn rank_grid(fonts: &Fonts, top: f32, value: impl Fn(usize) -> (String, bool)) {
    let w = (PW - 40. - 6. * 6.) / 7.;
    for rank in Rank::ALL {
        let i = rank.index();
        let r = Rect::new(20. + (i % 7) as f32 * (w + 6.), top + (i / 7) as f32 * 50., w, 45.);
        rounded(r, 8., FELT);
        let (text, possible) = value(i);
        fonts.bold.label(rank.label(), 16).center(r.x + w / 2., r.y + 19., if possible { IVORY } else { MINT });
        fonts.regular.label(&text, 14).fit(w - 4.).center(r.x + w / 2., r.y + 37., MINT);
    }
}

fn draw_odds_sheet(fonts: &Fonts, deck: &Deck, p: Portrait, odds: Option<&Tooltip>, known: &[Card], draw: bool) {
    let known_row = if known.is_empty() { 0. } else { 80. };
    let grid = if odds.is_some() { GRID + 26. } else { 0. };
    let top = p.primary(draw).y - 14. - known_row - grid;
    panel(p, top);
    let mut y = top;
    if !known.is_empty() {
        fonts.bold.label("Known in their hand", 20).draw(20., y + 32., GOLD);
        cards_in_line(deck, known, 20., y + 43.);
        y += known_row;
    }
    if let Some(Tooltip { heading, explanation, ranks: Ranks::Chances(chances) }) = odds {
        fonts.bold.label(heading, 20).fit(PW - 40.).draw(20., y + 32., GOLD);
        fonts.regular.label(explanation, 14).draw(20., y + 51., MINT);
        rank_grid(fonts, y + 62., |i| (percent(chances[i]), chances[i] > 0.));
    }
    if draw {
        button(fonts, p.primary(true), "Draw blind", GOLD, INK);
        outline(fonts, p.secondary(), "Back", BELT, IVORY);
    } else {
        outline(fonts, p.primary(false), "Back to game", BELT, IVORY);
    }
}

fn draw_rules(fonts: &Fonts, p: Portrait, house: bool) {
    let common = [
        rules_text::GOAL,
        rules_text::BEAT_TOP,
        rules_text::CLEARS,
        "Tap a card to raise it, then more of the same rank to add them. Press Play, or flick the cards up.",
        rules_text::ZONES,
    ];
    let own: &[&str] = if house {
        &[
            "You may take the pile or try the stock even if you can play.",
            rules_text::LAST_CARD,
            "Straights: 3+ consecutive ranks from 2–9 or J–A. Any suit. The lowest must play; the highest goes on top.",
        ]
    } else {
        &[
            "Before the start, tap a hand card and then one of your table cards to swap them. Equal ranks stack instead, on either side, and end the swaps.",
            rules_text::NO_MOVE,
        ]
    };
    let last = [rules_text::BLIND_FAILS, rules_text::REPETITION];
    let back = p.primary(false);
    // The longest rules still fit a short screen in a smaller size.
    let (size, step, lines) = [(16, 21., 8.), (15, 19., 6.), (14, 17., 4.), (13, 16., 3.)]
        .into_iter()
        .map(|(size, step, gap)| {
            let mut y = 0.;
            let mut lines = Vec::new();
            for rule in common.iter().chain(own).chain(&last) {
                for line in wrap(&fonts.regular, rule, size, PW - 40.) {
                    lines.push((y, line));
                    y += step;
                }
                y += gap;
            }
            (size, y, lines)
        })
        .enumerate()
        .find(|(i, (_, height, _))| *i == 3 || *height < back.y - 90.)
        .map(|(_, fitted)| fitted)
        .expect("the smallest size is always accepted");
    let top = back.y - step - 58.;
    panel(p, top);
    fonts.bold.label(if house { "House rules" } else { "Standard rules" }, 20).draw(20., top + 32., IVORY);
    for (y, line) in lines {
        fonts.regular.label(&line, size).draw(20., top + 60. + y, MINT);
    }
    outline(fonts, back, "Back to game", BELT, IVORY);
}

fn draw_new_game(fonts: &Fonts, p: Portrait, config: NewGame) {
    let house = config.rules == RuleSet::House;
    let slots = slots(house, config.can_cancel);
    draw_rectangle(-PW, 0., 3. * PW, p.h, BELT);
    let colors = |on| if on { (MINT, INK) } else { (CHOICE, IVORY) };
    let choice = |r: Rect, label: &str, on| {
        let (fill, ink) = colors(on);
        rounded(r, 9., fill);
        fonts.bold.label(label, 16).fit(r.w - 8.).center(r.x + r.w / 2., r.y + r.h / 2. + 6., ink);
    };
    fonts.bold.label("PALACE", 32).draw(20., 48., IVORY);
    fonts.bold.label("Rules", 16).draw(20., 84., IVORY);
    choice(slots.standard, "Standard", !house);
    choice(slots.house, "House", house);
    if house {
        fonts.bold.label("Cards per row", 16).draw(20., 168., IVORY);
        for size in DealSize::ALL {
            choice(size_rect(size), &size.get().to_string(), size == config.house_size);
        }
    }
    fonts.bold.label("Opponent", 16).draw(20., slots.opponents[0].y - 10., IVORY);
    for (level, r) in config.opponent_buttons() {
        let on = level == config.difficulty;
        let (fill, ink) = colors(on);
        rounded(r, 10., fill);
        let y = r.y + r.h / 2.;
        fonts.bold.label(level.labels(house).0, 17).draw(r.x + 14., y - 3., ink);
        let detail = opponent_detail(level, house);
        fonts.regular.label(detail, 13).fit(r.w - 28.).draw(r.x + 14., y + 16., if on { INK } else { MINT });
    }
    if config.can_cancel {
        outline(fonts, slots.cancel, "Cancel", BELT, IVORY);
    }
    button(fonts, slots.deal, "Deal cards", GOLD, INK);
}
