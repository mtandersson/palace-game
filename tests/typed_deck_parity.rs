
// Games seeded before the typed-deck change. Encode card identities explicitly
// so Rust's Debug format and enum layout are not part of this fixture protocol.
use palace::{Card, DealSize, Game, RuleSet};
use palace::bot::{ClearReason, PublicEvent, RevealSource, VisibleZone};
use palace::counting::Concealed;

fn snapshot(game: &Game, digest: &mut u64) {
    fn push(digest: &mut u64, byte: u8) {
        *digest = (*digest ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    fn cards(digest: &mut u64, cards: &[Card]) {
        push(digest, cards.len() as u8);
        for c in cards {
            push(digest, u8::from(c.rank));
            push(digest, u8::from(c.suit));
        }
    }
    push(digest, game.turn as u8);
    push(digest, game.winner.map_or(2, |seat| seat as u8));
    push(digest, u8::from(game.is_draw()));
    for p in &game.players {
        cards(digest, &p.hand);
        cards(digest, &p.open);
        cards(digest, &p.hidden);
    }
    cards(digest, &game.stock);
    cards(digest, &game.pile);
    let view = game.observation();
    push(digest, view.history.len() as u8);
    for e in view.history {
        match e {
            PublicEvent::Played { seat, from, cards: played } => {
                push(digest, 0);
                push(digest, seat as u8);
                push(digest, u8::from(from == VisibleZone::Open));
                cards(digest, &played);
            }
            PublicEvent::Revealed { seat, from, card, accepted } => {
                push(digest, 1);
                push(digest, seat as u8);
                push(digest, u8::from(from == RevealSource::Stock));
                cards(digest, &[card]);
                push(digest, u8::from(accepted));
            }
            PublicEvent::PickedUp { seat, cards: taken } => {
                push(digest, 2);
                push(digest, seat as u8);
                cards(digest, &taken);
            }
            PublicEvent::Passed { seat } => {
                push(digest, 3);
                push(digest, seat as u8);
            }
            PublicEvent::Cleared { seat, reason, count } => {
                push(digest, 4);
                push(digest, seat as u8);
                push(digest, u8::from(reason == ClearReason::FourOfAKind));
                push(digest, count as u8);
            }
        }
    }
    let knowledge = view.card_knowledge;
    cards(digest, &knowledge.known_opponent_hand);
    cards(digest, &knowledge.unknown);
    for zone in [Concealed::Stock, Concealed::OpponentHand, Concealed::Board] {
        let odds = knowledge.odds(zone);
        push(digest, odds.len() as u8);
        for odd in odds {
            cards(digest, &[odd.card]);
            // Integer nano-probabilities are insensitive to floating point
            // representation while still catching each identity's exact odds.
            for byte in ((odd.probability * 1_000_000_000.).round() as u32).to_le_bytes() {
                push(digest, byte);
            }
        }
    }
}

fn seeded_game(rules: RuleSet, size: DealSize, seed: u64) -> (u64, usize) {
    let mut game = Game::with_rules(seed, rules, size);
    let mut digest = 0xcbf29ce484222325;
    snapshot(&game, &mut digest);
    game.start();
    let mut moves = 0;
    while !game.is_finished() && moves < 500 {
        snapshot(&game, &mut digest);
        assert!(game.bot_turn());
        moves += 1;
    }
    snapshot(&game, &mut digest);
    (digest, moves)
}

#[test]
fn seeded_deals_rules_bots_and_counting_keep_legacy_behavior() {

    // Generated against 4199122, before Rank/Suit became typed. Each tuple
    // freezes the full identity/observation trace and its terminal move count.
    for (rules, size, seed, expected) in [
        (RuleSet::Standard, DealSize::STANDARD, 7, (18_154_536_650_173_849_284, 73)),
        (RuleSet::Standard, DealSize::ALL[7], 365, (4_441_604_285_505_636_706, 59)),
        (RuleSet::House, DealSize::ALL[0], 26, (2_011_378_201_225_563_469, 95)),
        (RuleSet::House, DealSize::STANDARD, 7, (17_467_031_344_484_072_381, 69)),
        (RuleSet::House, DealSize::ALL[7], 512, (5_065_291_526_033_033_728, 93)),
    ] {
        assert_eq!(seeded_game(rules, size, seed), expected, "{rules:?}, size {}, seed {seed}", size.get());
    }
}
