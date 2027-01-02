//! Immutable, observer-safe display projection. No draw calls, polling or
//! rule mutations; never forward a Game, a private slot, or a pending reveal.
pub(crate) use super::tooltip::{PileGroup, Ranks, Tooltip};
use super::{input::Controls, tooltip::CountHover, Difficulty, Flight, NewGame, PileClear, Table};
use crate::{box_rect, layout, motion, CW};
use macroquad::prelude::{vec2, Rect, Vec2};
use palace::counting::Concealed;
use palace::{Card, DrawReason, Rank, RuleSet, Zone};

#[derive(Debug, PartialEq)]
pub(crate) struct Frame<'a> {
    pub pointer: Vec2,
    pub new_game: Option<NewGame>,
    pub opponent: Difficulty,
    pub house: bool,
    pub can_set_rules: bool,
    pub counting: bool,
    pub takeover_table: bool,
    pub endgame_score: Option<u16>,
    pub help: bool,
    pub active: Option<usize>,
    pub hand_sizes: [usize; 2],
    pub cards: Vec<CardView>,
    pub stock: usize,
    pub pile: (usize, Option<Card>),
    pub cleared: Option<usize>,
    pub draw: Option<DrawReason>,
    pub heading: &'static str,
    pub stage: &'static str,
    pub message: &'a str,
    pub hint: &'static str,
    pub controls: Controls,
    /// Names the raised cards on the portrait play button.
    pub play_label: Option<String>,
    pub sheet: Option<SheetView>,
    /// With card counting, the chance that a blind draw allowed now can be played.
    pub draw_chance: Option<f64>,
    pub flights: Vec<MovingCard>,
    pub sweep: Option<Sweep>,
    pub pickup: Option<(Vec2, usize, Card)>,
    pub outcome: Option<(usize, f32)>,
    pub drag: Option<DragView>,
    pub tooltip: Option<Tooltip>,
    /// The current pile by move, top move first, while hovering over it,
    /// and whether that is the whole pile (card counting) or the top move.
    pub pile_moves: Option<(Vec<PileGroup>, bool)>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct CardView {
    pub at: Vec2,
    pub face: Option<Card>,
    pub highlight: bool,
    pub emphasized: bool,
    pub marked: bool,
    pub marker: Option<Marker>,
    /// What a tap here does with the card chosen before it.
    pub offer: Option<&'static str>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Marker {
    Available,
    Focus,
}

/// What a portrait bottom sheet shows.
#[derive(Debug, PartialEq)]
pub(crate) enum SheetView {
    Menu {
        /// The rows and whether each switch is on.
        rows: Vec<(super::sheet::MenuRow, Option<bool>)>,
    },
    Pile {
        groups: Vec<PileGroup>,
        /// Only with card counting.
        counts: Option<PileCounts>,
    },
    Odds {
        /// Missing when every card in the computer's hand is known.
        odds: Option<Tooltip>,
        known_hand: Vec<Card>,
        /// The sheet asks before it draws blind.
        draw: bool,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) struct PileCounts {
    /// Cards per rank that you have not seen.
    pub unseen: [usize; Rank::COUNT],
    pub cleared: [usize; Rank::COUNT],
    pub known_hand: Vec<Card>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct DragView {
    pub target_area: Option<Rect>,
    pub cards: Vec<(Vec2, Option<Card>)>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Sweep {
    pub elapsed: f32,
    pub progress: f32,
    pub count: usize,
    pub top: Card,
}

#[derive(Debug, PartialEq)]
pub(crate) struct MovingCard {
    pub at: Vec2,
    pub face: Option<Card>,
    pub width: f32,
    pub emphasized: bool,
    pub marked: bool,
}

impl Flight {
    fn project(&self, now: f64, cards: &mut Vec<MovingCard>) {
        let f = (self.progress(now) / self.reveal_portion).min(1.);
        let last = self.leading.len();
        let pile = layout::pile();
        let downward_play = self.to == pile && self.from.y < pile.y && !self.flip;
        for (i, &(from, face)) in self.leading.iter().enumerate() {
            let at = motion::arc(from, self.to, f, i, last, downward_play);
            cards.push(MovingCard { at, face: Some(face), width: CW, emphasized: true, marked: false });
        }
        let at = motion::arc(self.from, self.to, f, last, last, downward_play);
        let width = if self.flip { CW * motion::turn(f).width_scale } else { CW };
        let face = if self.is_revealing(now) { None } else { self.face };
        cards.push(MovingCard { at, face, width, emphasized: true, marked: true });
    }
}

impl PileClear {
    fn project(&self, now: f64) -> Sweep {
        let mut sequence = cardkit::animation::Timeline::default();
        sequence.then(Self::HOLD);
        let p = sequence.then(Self::DURATION - Self::HOLD).progress(now - self.began) as f32;
        Sweep { elapsed: (now - self.began) as f32, progress: p, count: self.count, top: self.top }
    }
}

// Canonical display order from the observer's public memory, never the
// opponent's private order. A likely rank is not an identified card.
pub(super) fn remembered_face(known: &[Card], slot: usize) -> Option<Card> {
    known.get(slot).copied()
}

impl Table {
    pub(crate) fn frame(&self, m: Vec2, now: f64) -> Frame<'_> {
        let t = self;
        let controls = t.controls(now);
        let house = t.game.rules() == RuleSet::House;
        let unlocked = !t.help && !t.in_motion(now);
        let active = unlocked && !t.game.is_finished() && !t.game.setup;
        let mine = controls.mine;
        let mut cards = Vec::new();
        let drag = t.drag();
        let playing_drag = t.play_drag();
        let dragging = drag.is_some() || playing_drag.is_some();
        let current_zone = t.game.zone();
        // Hold new info and odds until the play and subsequent draws finish,
        // but keep showing faces that were already known before the motion.
        let knowledge = (t.counting && !t.help && !t.in_motion(now)).then(|| t.game.card_knowledge(0)).flatten();
        let prep = t.bot_prep(now);
        let known_hand = if let Some(ref prep) = prep {
            if t.counting && !t.help {
                prep.known.as_slice()
            } else {
                &[]
            }
        } else {
            t.presented_opponent_hand(now, knowledge.as_ref())
        };
        let mut hover = None;
        // Every face-down table card has the same odds. Show them on the
        // opponent's, and on yours only once the opponent has none left.
        let theirs_left = !t.game.players[1].hidden.is_empty();
        let mut flights = Vec::new();
        let hovered = t.hovered_card(m, now);
        let dealing = t.motion_settings.animated() && now < t.deal_began + motion::DEAL_DURATION;
        let deal_size = t.game.deal_size().get();
        for who in [1, 0] {
            // In portrait the opponent's hand reaches in behind their table cards.
            let zones = if who == 1 && layout::portrait().is_some() { [2, 0, 1] } else { [0, 1, 2] };
            for z in zones {
                let is_hidden = z == 0;
                let player = &t.game.players[who];
                let (mut points, zone) = match z {
                    0 => (t.board_row(who, true), Zone::Hidden),
                    1 => (t.board_row(who, false), Zone::Open),
                    _ => (
                        if who == 1 {
                            if let Some(prep) = &prep {
                                layout::hand_row(1, prep.opponent_hand)
                            } else {
                                t.visible_opponent_row()
                            }
                        } else {
                            t.hand_row(0)
                        },
                        Zone::Hand,
                    ),
                };
                if who == 1 {
                    if let (Some(flight), Some((source, remaining))) = (&t.animations.flight, &t.animations.before.remaining) {
                        let starts: &[Vec2] = if zone == *source {
                            remaining
                        } else if zone == Zone::Hidden {
                            &t.animations.before.under_open
                        } else {
                            &[]
                        };
                        let progress = crate::ease(flight.progress(now));
                        for (at, start) in points.iter_mut().zip(starts) {
                            *at = start.lerp(*at, progress);
                        }
                    }
                }
                let staged_opponent = if who == 1 { prep.as_ref() } else { None };
                let staged_count = staged_opponent.and_then(|prep| match zone {
                    Zone::Open => Some(prep.open.len()),
                    Zone::Hand => Some(prep.opponent_hand),
                    Zone::Hidden => None,
                });
                let shown = staged_count.unwrap_or_else(|| if zone == Zone::Hand { t.visible_hand(who) } else { points.len() });
                let order = staged_count.map_or_else(|| t.display_order(who, zone), |n| (0..n).collect());
                for (slot, &i) in order.iter().enumerate() {
                    let swap = t.animations.setup_swap.as_ref();
                    if i >= shown
                        || swap.is_some_and(|s| s.hides(who, zone, i))
                        || drag.is_some_and(|g| g.hides(who, zone, i))
                        || playing_drag.is_some_and(|g| g.hides(who, zone, i))
                    {
                        continue;
                    }
                    if zone == Zone::Open
                        && t.game.setup
                        && t.animations.flight.iter().chain(&t.animations.setup_open_moves).any(|f| f.face == player.open.get(i).copied())
                    {
                        continue;
                    }
                    let staged_open = if who == 1 && zone == Zone::Open {
                        if let Some(ref prep) = prep {
                            match prep.open.get(i).copied().flatten() {
                                Some(card) => Some(card),
                                None => continue,
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let center = match swap {
                        Some(s) if who == 0 && zone == Zone::Hand => s.hand_at(i, now),
                        _ => staged_open.map_or_else(|| points[i], |(_, at)| at),
                    };
                    let selectable = !t.finish.active
                        && unlocked
                        && !dragging
                        && swap.is_none()
                        && (who == 0 || (t.game.setup && !house && z == 1))
                        && mine
                        && (if t.game.setup {
                            z == 2
                                || (z == 1
                                    && ((who == 0 && t.game.setup_slot(i).is_some())
                                        || t.selected.first().is_some_and(|&hand| t.allows_hand_drop(hand, who, i))))
                        } else {
                            match (&zone, &current_zone) {
                                (Zone::Hidden, Zone::Hidden) => true,
                                (Zone::Hand, Zone::Hand) | (Zone::Open, Zone::Open) => t.game.can_play(i) || t.game.can_mark_run(&[i]),
                                _ => false,
                            }
                        });
                    let selected = !dragging
                        && who == 0
                        && mine
                        && match (&zone, &current_zone) {
                            (Zone::Hand, _) if t.game.setup => t.selected.contains(&i),
                            (Zone::Hand, Zone::Hand) | (Zone::Open, Zone::Open) if !t.game.setup => t.selected.contains(&i),
                            _ => false,
                        };
                    let delta = if selected { layout::lift() } else { 0. };
                    let pos = center - vec2(0., delta);
                    let over = hovered == Some((who, zone, i));
                    let focused = !t.finish.active
                        && unlocked
                        && mine
                        && who == 0
                        && !t.game.setup
                        && t.keyboard_nav
                        && t.focus == slot
                        && zone == current_zone;
                    // The opponent row in counting mode is a display of set
                    // membership, not a reconstruction of actual hand slots.
                    let face = if is_hidden {
                        None
                    } else if z == 1 {
                        staged_open.map(|(card, _)| card).or_else(|| player.open.get(i).copied())
                    } else if who == 0 {
                        player.hand.get(i).copied()
                    } else {
                        remembered_face(known_hand, slot)
                    };
                    let (a, face, width, settled) = if dealing {
                        motion::deal(pos, 2 * (z * deal_size + slot) + who, 6 * deal_size, now - t.deal_began, face)
                    } else {
                        (pos, face, CW, true)
                    };
                    if knowledge.is_some() && settled && box_rect(a).contains(m) {
                        hover = match (is_hidden, who, z, face.is_some()) {
                            (true, 0, _, _) if theirs_left => None,
                            (true, _, _, _) => Some(CountHover::Unknown(Concealed::Board)),
                            (false, 1, 2, false) => Some(CountHover::Unknown(Concealed::OpponentHand)),
                            (false, 1, 2, true) => Some(CountHover::KnownHand),
                            // A face-up card drawn above a face-down row obscures it.
                            _ => None,
                        };
                    }
                    let portrait = layout::portrait().is_some();
                    if settled {
                        // Without a pointer, show where a raised card may go.
                        let offer = (t.tap_lifts && t.game.setup && unlocked && !dragging && !is_hidden)
                            .then(|| t.setup_offer(who, zone, i))
                            .flatten();
                        let matching = offer == Some("Stack");
                        let picked = who == 0 && zone == Zone::Open && t.picked_open() == Some(i);
                        let target = offer.is_some() || (zone == Zone::Open && drag.is_some_and(|g| g.allows(t, who, i)));
                        let highlighted = selectable && (over || (hovered.is_none() && focused));
                        let marker = if selectable && !selected && !highlighted {
                            Some(Marker::Available)
                        } else if focused && !selectable {
                            Some(Marker::Focus)
                        } else {
                            None
                        };
                        cards.push(CardView {
                            at: a,
                            face,
                            highlight: target || highlighted,
                            emphasized: target || selectable || selected || who != 0 || (portrait && zone != current_zone),
                            marked: selected || matching || picked || (target && over),
                            marker: marker.filter(|_| !portrait),
                            offer: offer.filter(|_| portrait),
                        });
                    } else {
                        flights.push(MovingCard { at: a, face, width, emphasized: face.is_some(), marked: false });
                    }
                }
            }
        }
        let (shown_count, shown_top) = t.displayed_pile_at(now);
        // Never project a pickup until the public stack actually lifts.
        let pickup = t.animations.flight.as_ref().and_then(|f| f.pickup_at(now)).map(|(at, stack)| (at, stack.count, stack.top));
        let sweeping = t.animations.flight.is_none() && t.animations.pile_clear.is_some();
        let pile = (shown_count, if sweeping { None } else { shown_top });
        if let Some(k) = &knowledge {
            if !k.cleared.is_empty() && layout::ui(false).cleared.contains(m) {
                hover = Some(CountHover::Cleared);
            }
            if !k.pile.is_empty() && box_rect(layout::pile()).contains(m) {
                hover = Some(CountHover::Pile);
            }
            if k.stock_count != 0 && box_rect(layout::stock()).contains(m) {
                hover = Some(CountHover::Unknown(Concealed::Stock));
            }
        }
        let tooltip = if let (false, Some(k), Some(target)) = (dragging, &knowledge, hover) {
            Tooltip::project(target, k, t.game.gamble_outcomes(0))
        } else {
            None
        };
        // Wait until the move in flight lands, so the list never reveals it early.
        let pile_moves = (!dragging && !t.game.setup && !t.help && !t.in_motion(now) && box_rect(layout::pile()).contains(m))
            .then(|| {
                let mut groups = super::tooltip::pile_groups(&t.game.pile, t.game.public_history());
                // Buried cards are a memory aid: only card counting shows them.
                if !t.counting {
                    groups.truncate(1);
                }
                (groups, t.counting)
            })
            .filter(|(groups, _)| !groups.is_empty());

        // Do not announce a result while the decisive card is still face down or in flight.
        let resolving = !t.game.setup && t.in_motion(now);
        let heading = if !t.animations.setup_returns.is_empty() {
            "Returning cards…"
        } else if resolving {
            "Playing…"
        } else if let Some(winner) = t.game.winner {
            if winner == 0 {
                "You won!"
            } else {
                "Computer wins"
            }
        } else if t.game.is_draw() {
            "Game over"
        } else if t.game.setup {
            "Before we start"
        } else if t.game.turn == 1 {
            "Computer's turn"
        } else {
            "Your turn"
        };
        let passing = mine && t.game.can_pass();
        let stage = if resolving || !t.animations.setup_returns.is_empty() {
            ""
        } else if t.game.is_draw() {
            "The game ended in a draw."
        } else if t.game.winner.is_some() {
            "Start a new game any time."
        } else if t.game.setup && house {
            "Stack or replace cards to prepare."
        } else if t.game.setup && !t.game.can_swap_open(0) {
            "Stack matching cards."
        } else if t.game.setup {
            "Match to stack or swap different ranks."
        } else if passing {
            "No legal finish. Pass this turn."
        } else if mine && house && !t.has_play() && t.game.stock.is_empty() {
            "No legal play. Take the pile."
        } else if t.can_gamble() && t.has_play() {
            "Play a card or click the stock"
        } else if t.can_gamble() {
            "Click the stock to draw blind"
        } else {
            match t.game.zone() {
                Zone::Hand => "Play from your hand",
                Zone::Open => "Play your face-up cards",
                Zone::Hidden => "Play your hidden cards",
            }
        };

        if let Some(ref prep) = prep {
            for &(at, face) in &prep.moving {
                flights.push(MovingCard { at, face, width: CW, emphasized: true, marked: true });
            }
        }
        for flight in t.animations.setup_returns.iter().chain(&t.animations.setup_open_moves) {
            flight.project(now, &mut flights);
        }
        let mut sweep = None;
        if let Some(swap) = &t.animations.setup_swap {
            let (out, incoming) = swap.positions(now);
            for (at, face) in [(incoming, swap.incoming), (out, swap.outgoing)] {
                flights.push(MovingCard { at, face: Some(face), width: CW, emphasized: true, marked: true });
            }
        } else if let Some(f) = &t.animations.flight {
            if pickup.is_none() {
                f.project(now, &mut flights);
            }
        } else if let Some(clear) = &t.animations.pile_clear {
            sweep = Some(clear.project(now));
        } else if let Some(draw) = t.animations.moving_refill() {
            draw.project(now, &mut flights);
        }

        let hidden_turn = matches!(t.game.zone(), Zone::Hidden);
        let input = mine && unlocked && !dragging && !t.finish.active;
        let shown = if prep.is_some() {
            if dealing {
                "Dealing cards…"
            } else {
                "The computer is arranging its face-up cards."
            }
        } else if let Some(grab) = drag {
            grab.hint(t)
        } else if let Some(g) = playing_drag {
            g.hint()
        } else if t.animations.flight.as_ref().is_some_and(|f| f.is_revealing(now)) {
            "Revealing a card…"
        } else {
            layout::portrait().and_then(|_| t.setup_prompt()).unwrap_or(t.message.as_str())
        };
        let hint = if t.finish.active {
            "F or Esc: stop and play yourself"
        } else if dragging {
            "Release over a highlighted target   ·   Esc or right-click to cancel"
        } else if t.game.setup && house {
            "Drag any card to move it   ·   Fill all empty slots before starting"
        } else if t.game.setup {
            "Drag or click to swap or stack   ·   Switch mode on the right   ·   Enter: start"
        } else if input && !t.game.setup && !hidden_turn && t.has_play() {
            if house && t.selected.is_empty() {
                "Click or drag to play   ·   Shift-click or right-click to mark a set or straight"
            } else if house {
                "Mark equal ranks or a straight   ·   Click last or Enter to play   ·   Esc clears"
            } else if t.selected.is_empty() {
                "Click to play   ·   Pair: right-click or Shift-click the first, then click the other"
            } else {
                "Click a match or drag a marked card to play the group   ·   Enter: play marked"
            }
        } else {
            "Enter: play   ·   P: pick up   ·   H: rules   ·   M: reduce motion"
        };
        let drag_view = drag.map(|grab| grab.preview(t, m)).or_else(|| playing_drag.map(|grab| grab.preview(m)));
        let endgame_score = if knowledge.is_some()
            && active
            && t.game.turn == 0
            && (!house || matches!(deal_size, 3 | 4))
            && t.new_game.is_none()
            && t.game.stock.is_empty()
            && t.game.pile.is_empty()
            && (46..=50).contains(&t.game.discarded_count())
        {
            t.endgame_score.borrow_mut().points(&t.game.observation())
        } else {
            None
        };
        Frame {
            pointer: m,
            new_game: t.new_game,
            opponent: t.opponent,
            house,
            can_set_rules: t.can_change_rules(),
            counting: t.counting,
            takeover_table: t.finish.active
                && (t.game.rules() == RuleSet::Standard || palace::hard_bot::hard_available(t.game.rules(), t.game.deal_size())),
            endgame_score,
            help: t.help,
            active: active.then_some(t.game.turn),
            hand_sizes: [t.visible_hand(0), prep.as_ref().map_or_else(|| t.visible_hand(1), |p| p.opponent_hand)],
            cards,
            stock: prep.as_ref().and_then(|p| p.stock).unwrap_or_else(|| t.visible_stock()),
            pile,
            cleared: if t.game.setup { None } else { knowledge.as_ref().map(|k| k.cleared.len()) },
            draw: if resolving { None } else { t.game.draw_reason() },
            heading,
            stage,
            message: shown,
            hint,
            play_label: t.play_label(&controls),
            sheet: t.sheet_view(knowledge.as_ref()),
            draw_chance: knowledge.as_ref().and_then(|k| super::tooltip::draw_chance(k, t.game.gamble_outcomes(0))),
            controls,
            flights,
            sweep,
            pickup,
            outcome: if t.help { None } else { t.outcome.progress(now) },
            drag: drag_view,
            tooltip,
            pile_moves,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Input;
    use crate::PILE;
    use palace::DealSize;

    #[test]
    #[ignore = "requires the full Standard table"]
    fn real_standard_score_only_appears_with_counting() {
        let mut table = Table::new(0., true);
        for seed in 0..100 {
            table.game = palace::rl::standard_deal(seed);
            for _ in 0..palace::rl::MAX_PLIES {
                if table.game.is_finished() {
                    break;
                }
                if table.game.turn == 0 && table.game.pile.is_empty() && table.game.discarded_count() >= 46 {
                    table.counting = false;
                    assert!(table.frame(Vec2::ZERO, 10.).endgame_score.is_none());
                    table.counting = true;
                    if let Some(points) = table.frame(Vec2::ZERO, 10.).endgame_score {
                        eprintln!("Seed {seed}, player score {points}");
                        assert!(points <= 65534);
                        return;
                    }
                }
                table.game.try_bot_turn().unwrap();
            }
        }
        panic!("no covered Standard player turn");
    }

    #[test]
    fn pile_hover_lists_buried_moves_only_with_card_counting() {
        let mut table = Table::from_seed(0., true, RuleSet::House, DealSize::new(3).unwrap(), 10);
        table.step(Input { confirm: true, ..Input::default() }, 5.);
        let over_pile = PILE + vec2(CW / 2., 20.);
        let moves = |table: &Table| {
            table
                .frame(over_pile, 100.)
                .pile_moves
                .map(|(groups, whole)| (groups.len(), groups.iter().map(|g| g.cards.len()).sum::<usize>(), whole))
        };
        // Play until the pile holds at least two moves.
        for _ in 0..200 {
            table.counting = true;
            if moves(&table).is_some_and(|(n, _, _)| n >= 2) {
                break;
            }
            assert!(table.game.bot_turn());
        }
        let (n, cards, whole) = moves(&table).expect("pile panel while hovering");
        assert!(n >= 2 && whole);
        assert_eq!(cards, table.game.pile.len());
        table.counting = false;
        assert_eq!(moves(&table).map(|(n, _, whole)| (n, whole)), Some((1, false)));
    }

    #[test]
    fn own_face_down_odds_show_only_once_the_opponent_has_none() {
        let mut table = Table::from_seed(0., true, RuleSet::House, DealSize::new(3).unwrap(), 10);
        table.step(Input { confirm: true, ..Input::default() }, 5.);
        table.counting = true;
        let hidden_at = |table: &Table, who: usize| table.zone_row(who, Zone::Hidden)[0] + vec2(CW / 2., 4.); // Above the face-up card.
        let odds = |table: &Table, at: Vec2| {
            table.frame(at, 100.).tooltip.is_some_and(|tip| matches!(tip.ranks, super::super::tooltip::Ranks::Chances(_)))
        };
        let (mine, theirs) = (hidden_at(&table, 0), hidden_at(&table, 1));
        assert!(odds(&table, theirs), "the opponent's face-down card shows odds");
        assert!(!odds(&table, mine), "your own face-down card adds nothing while theirs remain");
        // Keep every card accounted for, so the odds stay valid.
        let gone: Vec<_> = std::mem::take(&mut table.game.players[1].hidden);
        table.game.pile.extend(gone);
        assert!(odds(&table, mine), "your own shows odds once theirs are gone");
    }

    #[test]
    fn repeated_position_draw_waits_for_the_pickup_and_resets_on_redeal() {
        for (rules, seed) in [(RuleSet::House, 10), (RuleSet::Standard, 9)] {
            for reduced in [false, true] {
                let mut table = Table::from_seed(0., reduced, rules, DealSize::new(4).unwrap(), seed);
                table.step(Input { confirm: true, ..Input::default() }, 5.);
                // Reach a real cycle from a complete deal, then press P through
                // the normal UI for the third occurrence.
                if rules == RuleSet::Standard {
                    let mut bot = palace::rl::RandomBot(seed);
                    for _ in 0..218 {
                        table.game.bot_turn_with(&mut bot).unwrap();
                    }
                } else {
                    for _ in 0..63 {
                        assert!(table.game.bot_turn());
                    }
                }
                assert!(table.controls(10.).take.unwrap().enabled);
                table.step(Input { pickup: true, ..Input::default() }, 10.);
                assert_eq!(table.game.draw_reason(), Some(DrawReason::ThreefoldRepetition));
                if !reduced {
                    let frame = table.frame(Vec2::ZERO, 10.01);
                    assert_eq!((frame.heading, frame.stage), ("Playing…", ""));
                    assert_eq!(frame.draw, None);
                }
                let now = if reduced { 10. } else { 12. };
                table.step(Input::default(), now);
                let frame = table.frame(Vec2::ZERO, now);
                assert_eq!((frame.heading, frame.stage), ("Game over", "The game ended in a draw."));
                assert_eq!(frame.draw, Some(DrawReason::ThreefoldRepetition));
                assert!(!frame.controls.can_interact && frame.active.is_none() && frame.outcome.is_none());
                let pointer = vec2(crate::NEXT_GAME.x + 5., crate::NEXT_GAME.y + 5.);
                table.step(Input { click: !reduced, confirm: reduced, pointer, ..Input::default() }, 13.);
                assert!(table.new_game.is_some());
                table.step(Input { cancel: true, ..Input::default() }, 13.001);
                assert!(table.new_game.is_none() && table.game.is_draw());
                let pointer = vec2(crate::RESTART.x + 5., crate::RESTART.y + 5.);
                table.step(Input { click: true, pointer, ..Input::default() }, 13.002);
                assert!(table.new_game.is_some());
                table.step(Input { confirm: true, ..Input::default() }, 13.01);
                assert!(table.game.setup && !table.game.is_finished());
            }
        }
    }
}
