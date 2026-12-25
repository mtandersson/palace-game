//! Pure count/odds and move-history projection. No game, deck, pointer or
//! renderer access.
#[cfg(test)]
use palace::bot::ClearReason;
use palace::bot::{PublicEvent, RevealSource, VisibleZone};
use palace::counting::{CardKnowledge, CardOdds, Concealed};
use palace::{Card, Rank};

#[derive(Clone, Copy)]
pub(super) enum CountHover {
    Unknown(Concealed),
    KnownHand,
    Pile,
    Cleared,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Ranks {
    Counts([usize; Rank::COUNT]),
    Chances([f64; Rank::COUNT]),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Tooltip {
    pub heading: String,
    pub explanation: &'static str,
    pub ranks: Ranks,
}

/// A short name for a public play: one card in full, a group by count and
/// rank, a straight by its ends (suits never matter for either).
pub(super) fn play_summary(cards: &[Card]) -> String {
    let word = |n: usize| ["", "one", "two", "three", "four", "five", "six", "seven", "eight"].get(n).copied().unwrap_or("many");
    match cards {
        [] => "nothing".into(),
        [card] => card.to_string(),
        [first, rest @ ..] if rest.iter().all(|c| c.rank == first.rank) => format!("{} {}s", word(cards.len()), first.rank),
        _ => {
            let low = cards.iter().map(|c| c.rank).min().expect("nonempty");
            let high = cards.iter().map(|c| c.rank).max().expect("nonempty");
            format!("the straight {low}\u{2013}{high}")
        }
    }
}

/// One move's cards still in the pile, as shown when hovering over it.
#[derive(Debug, PartialEq)]
pub(crate) struct PileGroup {
    /// "You", "Computer", or "Earlier" for cards older than the history.
    pub who: &'static str,
    /// Where the cards came from when that is not the hand.
    pub note: &'static str,
    /// Bottom to top, exactly as they lie in the pile.
    pub cards: Vec<Card>,
}

/// The current pile split into the moves that built it, top move first.
/// The cards come from the pile itself; the public history only decides
/// where one move ends and who made it.
pub(super) fn pile_groups<'a>(pile: &[Card], events: impl DoubleEndedIterator<Item = &'a PublicEvent>) -> Vec<PileGroup> {
    let who = |seat: usize| if seat == 0 { "You" } else { "Computer" };
    let mut moves = Vec::new();
    for event in events.rev() {
        let (seat, note, count) = match event {
            PublicEvent::Cleared { .. } | PublicEvent::PickedUp { .. } => break,
            PublicEvent::Played { seat, from, cards } => {
                (*seat, if *from == VisibleZone::Open { "from the table" } else { "" }, cards.len())
            }
            PublicEvent::Revealed { seat, from, accepted: true, .. } => {
                (*seat, if *from == RevealSource::Stock { "from the stock" } else { "hidden card" }, 1)
            }
            PublicEvent::Revealed { .. } | PublicEvent::Passed { .. } => continue,
        };
        moves.push((who(seat), note, count));
    }
    let mut groups = Vec::new();
    let mut top = pile.len();
    for (who, note, count) in moves {
        let Some(bottom) = top.checked_sub(count) else {
            // History and pile disagree: show the pile as it is.
            return vec![PileGroup { who: "Earlier", note: "", cards: pile.to_vec() }];
        };
        groups.push(PileGroup { who, note, cards: pile[bottom..top].to_vec() });
        top = bottom;
    }
    if top > 0 {
        groups.push(PileGroup { who: "Earlier", note: "", cards: pile[..top].to_vec() });
    }
    groups
}

pub(super) fn count_tooltip_ranks(cards: &[Card]) -> [usize; Rank::COUNT] {
    let mut ranks = [0; Rank::COUNT];
    for card in cards {
        ranks[card.rank.index()] += 1;
    }
    ranks
}

fn estimate_tooltip_ranks(odds: &[CardOdds]) -> Option<[f64; Rank::COUNT]> {
    let mut ranks = [0.; Rank::COUNT];
    for odd in odds {
        if !(0.0..=1.0).contains(&odd.probability) {
            return None;
        }
        ranks[odd.card.rank.index()] += odd.probability;
    }
    // A missing distribution is not an estimate of zero.
    ((ranks.iter().sum::<f64>() - 1.).abs() < 1e-9).then_some(ranks)
}

fn playable_share(outcomes: Option<[bool; Rank::COUNT]>, ranks: &[f64; Rank::COUNT]) -> Option<f64> {
    let playable = outcomes?;
    // Empty odds mean the estimate is unavailable, not a 0% chance.
    if !ranks.iter().any(|&p| p > 0.) {
        return None;
    }
    Some(ranks.iter().zip(playable).filter_map(|(&p, accepted)| accepted.then_some(p)).sum())
}

fn stock_heading(outcomes: Option<[bool; Rank::COUNT]>, ranks: &[f64; Rank::COUNT]) -> Option<String> {
    playable_share(outcomes, ranks).map(|chance| format!("Chance to play this draw: {:.1}%", chance * 100.))
}

/// The chance that a legal blind draw from the stock can be played.
pub(super) fn draw_chance(k: &CardKnowledge, outcomes: Option<[bool; Rank::COUNT]>) -> Option<f64> {
    playable_share(outcomes, &estimate_tooltip_ranks(&k.odds(Concealed::Stock))?)
}

impl Tooltip {
    pub(super) fn project(hover: CountHover, k: &CardKnowledge, outcomes: Option<[bool; Rank::COUNT]>) -> Option<Self> {
        let (heading, cards, explanation) = match hover {
            CountHover::KnownHand => ("Known in their hand", &k.known_opponent_hand, "Known cards, not their hand positions."),
            CountHover::Pile => ("Current pile", &k.pile, "All ranks in the current pile."),
            CountHover::Cleared => ("Cleared cards", &k.cleared, "These ranks have been cleared."),
            CountHover::Unknown(zone) => {
                let ranks = estimate_tooltip_ranks(&k.odds(zone))?;
                let heading = match zone {
                    Concealed::OpponentHand => "Unknown card in their hand".into(),
                    Concealed::Board => "Face-down table card".into(),
                    Concealed::Stock => stock_heading(outcomes, &ranks).unwrap_or_else(|| "Next stock card".into()),
                };
                return Some(Self { heading, explanation: "Estimate based on the unseen cards.", ranks: Ranks::Chances(ranks) });
            }
        };
        Some(Self { heading: heading.into(), explanation, ranks: Ranks::Counts(count_tooltip_ranks(cards)) })
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn c(rank: u8, suit: u8) -> Card {
        Card::try_from((rank, suit)).unwrap()
    }

    #[test]
    fn summarizes_singles_groups_and_straights() {
        assert_eq!(play_summary(&[c(9, 2)]), c(9, 2).to_string());
        assert_eq!(play_summary(&[c(7, 0), c(7, 3)]), "two 7s");
        assert_eq!(play_summary(&[c(2, 0), c(3, 1), c(4, 2), c(9, 1), c(5, 0), c(6, 1), c(7, 2), c(8, 3)]), "the straight 2\u{2013}9");
    }

    #[test]
    fn splits_the_current_pile_into_moves_top_first() {
        let (q, nine, two) = (c(12, 1), c(9, 0), c(2, 3));
        let straight = [c(3, 0), c(4, 1), c(5, 2)];
        let events = [
            PublicEvent::Played { seat: 1, from: VisibleZone::Hand, cards: vec![c(10, 0)] },
            PublicEvent::Cleared { seat: 1, reason: ClearReason::Ten, count: 4 },
            PublicEvent::Played { seat: 1, from: VisibleZone::Hand, cards: vec![q] },
            PublicEvent::Revealed { seat: 0, from: RevealSource::Stock, card: two, accepted: true },
            PublicEvent::Passed { seat: 1 },
            PublicEvent::Played { seat: 1, from: VisibleZone::Open, cards: straight.to_vec() },
        ];
        let pile = [q, two, straight[0], straight[1], straight[2]];
        let groups = pile_groups(&pile, events.iter());
        assert_eq!(
            groups,
            [
                PileGroup { who: "Computer", note: "from the table", cards: straight.to_vec() },
                PileGroup { who: "You", note: "from the stock", cards: vec![two] },
                PileGroup { who: "Computer", note: "", cards: vec![q] },
            ]
        );
        // Cards older than the remembered history are still shown.
        let deeper = [nine, q, two, straight[0], straight[1], straight[2]];
        assert_eq!(pile_groups(&deeper, events.iter()).last().unwrap(), &PileGroup { who: "Earlier", note: "", cards: vec![nine] });
        // A failed reveal and pickup leave nothing to show.
        let picked = [
            PublicEvent::Revealed { seat: 1, from: RevealSource::Blind, card: nine, accepted: false },
            PublicEvent::PickedUp { seat: 1, cards: vec![nine] },
        ];
        assert!(pile_groups(&[], picked.iter()).is_empty());
    }
}

#[cfg(test)]
mod counting_ui_tests {
    use super::super::view::remembered_face;
    use super::*;
    use palace::{Game, RuleSet, Suit};

    fn last_draw(rules: RuleSet, top: u8) -> Game {
        let c = |rank| Card::new(Rank::try_from(rank).unwrap(), Suit::Spades);
        let mut game = Game::new(1);
        assert!(game.set_rules(rules));
        game.setup = false;
        game.players[0].hand = vec![c(3), c(5), c(6)];
        game.players[0].hidden = vec![c(7)];
        game.players[1].hand = vec![c(2), c(10)];
        game.players[1].hidden = vec![c(13), c(14)];
        game.stock = vec![c(8)];
        // All remaining cards are public. The top has a different suit.
        for p in &mut game.players {
            p.open.clear();
        }
        let visible_top = Card::try_from((top, 1)).unwrap();
        game.pile = Card::deck()
            .filter(|card| {
                *card != visible_top
                    && !game.stock.contains(card)
                    && !game.players.iter().any(|p| p.hand.contains(card) || p.hidden.contains(card))
            })
            .collect();
        game.pile.push(visible_top);
        game
    }

    fn header(game: &Game) -> Option<String> {
        let odds = game.card_knowledge(0).unwrap().odds(Concealed::Stock);
        stock_heading(game.gamble_outcomes(0), &estimate_tooltip_ranks(&odds)?)
    }

    #[test]
    fn stock_header_sums_unrounded_odds_without_peeking_at_the_last_card() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            let mut game = last_draw(rules, 13);
            // 2, 10, K and A play on K. The unseen 7 and 8 do not.
            let expected = header(&game);
            assert_eq!(expected.as_deref(), Some("Chance to play this draw: 66.7%"));
            let mut failed = game.clone();
            assert!(failed.gamble() && failed.pile.is_empty());
            std::mem::swap(&mut game.stock[0], &mut game.players[1].hand[0]);
            let [human, bot] = &mut game.players;
            std::mem::swap(&mut human.hidden[0], &mut bot.hidden[0]);
            assert_eq!(header(&game), expected);
            assert!(game.gamble() && game.pile.last().unwrap().rank == Rank::Two);
            assert!(header(&game).is_none());
        }
    }

    #[test]
    fn stock_header_requires_a_legal_human_draw_and_valid_estimate() {
        let standard = last_draw(RuleSet::Standard, 2);
        assert!(standard.can_play(0));
        assert!(header(&standard).is_none());
        let mut house = last_draw(RuleSet::House, 2);
        assert_eq!(header(&house).as_deref(), Some("Chance to play this draw: 100.0%"));
        assert_eq!(stock_heading(house.gamble_outcomes(0), &[0.; Rank::COUNT]), None);
        let mut all_low = [0.; Rank::COUNT];
        all_low[Rank::Three.index()] = 1.; // A three never plays on a king.
        let high = last_draw(RuleSet::Standard, 13);
        assert_eq!(stock_heading(high.gamble_outcomes(0), &all_low).as_deref(), Some("Chance to play this draw: 0.0%"));
        house.turn = 1;
        assert!(house.can_gamble());
        assert!(header(&house).is_none());
        house.turn = 0;
        house.winner = Some(0);
        assert!(header(&house).is_none());

        let mut opening = Game::new(261);
        opening.set_rules(RuleSet::House);
        assert!(header(&opening).is_none());
        opening.start();
        assert_eq!(opening.turn, 0);
        assert_eq!(header(&opening).as_deref(), Some("Chance to play this draw: 100.0%"));
    }

    #[test]
    fn public_pickup_shows_exact_faces_first_and_keeps_the_other_cards_hidden() {
        let mut game = (0..1000)
            .map(Game::new)
            .find(|game| {
                game.players[1].hand.iter().all(|c| !matches!(c.rank, Rank::Two | Rank::Ten | Rank::Ace))
                    && game.stock.iter().filter(|c| c.rank == Rank::Ace).count() >= 2
            })
            .unwrap();
        game.setup = false;
        game.turn = 1;
        let mut aces = Vec::new();
        for _ in 0..2 {
            let i = game.stock.iter().position(|c| c.rank == Rank::Ace).unwrap();
            aces.push(game.stock.remove(i));
        }
        game.pile = aces.clone();
        assert!(game.pickup());
        aces.sort_by_key(|c| c.suit);
        for _ in 0..2 {
            let view = game.card_knowledge(0).unwrap();
            assert_eq!(remembered_face(&view.known_opponent_hand, 0), Some(aces[0]));
            assert_eq!(remembered_face(&view.known_opponent_hand, 1), Some(aces[1]));
            assert_eq!(remembered_face(&view.known_opponent_hand, 2), None);
            assert_eq!(remembered_face(&[], 0), None);
            let ranks = estimate_tooltip_ranks(&view.odds(Concealed::OpponentHand)).unwrap();
            assert!((ranks.iter().sum::<f64>() - 1.).abs() < 1e-10);
            assert_eq!(ranks[Rank::Ace.index()], 0.);
            game.players[1].hand.reverse();
        }
    }

    #[test]
    fn counting_groups_suits_into_one_row_per_rank() {
        let eight_a = Card::new(Rank::Eight, Suit::Spades);
        let eight_b = Card::new(Rank::Eight, Suit::Diamonds);
        let ten = Card::new(Rank::Ten, Suit::Clubs);
        let ranks = count_tooltip_ranks(&[eight_a, eight_b, ten]);
        assert_eq!((ranks[Rank::Eight.index()], ranks[Rank::Ten.index()], ranks.iter().sum::<usize>()), (2, 1, 3));
        let odds = estimate_tooltip_ranks(&[
            CardOdds { card: eight_a, probability: 0.125 },
            CardOdds { card: eight_b, probability: 0.25 },
            CardOdds { card: ten, probability: 0.625 },
        ])
        .unwrap();
        assert_eq!((odds[Rank::Eight.index()], odds[Rank::Ten.index()], odds.iter().sum::<f64>()), (0.375, 0.625, 1.));
    }

    #[test]
    fn rejects_incomplete_or_nonfinite_distributions() {
        let card = Card::new(Rank::Six, Suit::Hearts);
        assert_eq!(estimate_tooltip_ranks(&[]), None);
        for probability in [0.25, -0.5, 1.1, f64::NAN, f64::INFINITY] {
            assert_eq!(estimate_tooltip_ranks(&[CardOdds { card, probability }]), None);
        }
        let game = last_draw(RuleSet::House, 13);
        let k = game.card_knowledge(0).unwrap();
        let data = Tooltip::project(CountHover::Unknown(Concealed::Stock), &k, game.gamble_outcomes(0)).unwrap();
        assert_eq!(data.heading, "Chance to play this draw: 66.7%");
        assert!(matches!(data.ranks, Ranks::Chances(_)));
        assert!(matches!(Tooltip::project(CountHover::Pile, &k, None).unwrap().ranks, Ranks::Counts(_)));
    }
}
