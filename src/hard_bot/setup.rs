//! L13 opening arrangement from archive/house-ladder/l13 (91126f5).
//! The opening uses only the acting seat's hand and public board.
use crate::bot::house_ladder::{Capacity, CapacityGuard};
use crate::{reserve_value, Card, Game};
#[cfg(test)]
use crate::{DealSize, RuleSet};

/// Parameters of an opening only. A candidate sees only its own movable cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub stack_limit: usize,
    pub split_ten: i32,
    pub low_match: i32,
    pub shape: i32,
    pub pair: i32,
    pub run: i32,
    pub low_pairs: i32,
    pub tens: i32,
    pub twos: i32,
    pub court: i32,
    pub prior: i32,
    pub ace: i32,
    pub straight_hand: i32,
    pub keep_known_private: i32,
}

impl Plan {
    const DEFAULT: Self = Self {
        split_ten: 0,
        low_match: 0,
        shape: 0,
        stack_limit: 0,
        pair: 0,
        run: 0,
        low_pairs: 0,
        tens: 0,
        twos: 0,
        court: 0,
        prior: 1,
        ace: 0,
        straight_hand: 0,
        keep_known_private: 0,
    };
    pub fn from_name(name: &str, n: usize) -> Self {
        let mut p = Self::DEFAULT;
        match name {
            "l8" | "l9" | "l10" => (),
            "hand10" => p.tens = -100,
            "hand2" => p.twos = -100,
            "handA" => p.ace = -100,
            "handcourt" => p.court = -100,
            "low" => p.prior = -1,
            "private" => p.keep_known_private = 100,
            "pairs" => p.pair = 100,
            "runs" => p.run = 100,
            "handruns" => p.straight_hand = 100,
            "one" => p.stack_limit = 1,
            "all" => p.stack_limit = 16,
            "two" => p.stack_limit = 2,
            "three" => p.stack_limit = 3,
            "pair3" => {
                p.stack_limit = 16;
                if n == 3 {
                    p.pair = 6;
                }
            }
            "run4" => {
                p.stack_limit = 16;
                if n == 4 {
                    p.run = 8;
                }
            }
            "pair6" => {
                p.stack_limit = 16;
                p.pair = 6;
            }
            "run6" => {
                p.stack_limit = 16;
                p.run = 6;
            }
            "boost2" => {
                p.stack_limit = 16;
                p.twos = 4;
            }
            "less2" => {
                p.stack_limit = 16;
                p.twos = -3;
            }
            "moreA" => {
                p.stack_limit = 16;
                p.ace = 4;
            }
            "highpairs" => {
                p.stack_limit = 16;
                p.pair = 5;
                p.low_pairs = -5;
            }
            "mixed" => p.stack_limit = n - 2,
            // Keep a reset in hand instead of displacing an eight or better
            // on the open row. Still keep it open ahead of a seven or below.
            "reorder" => {
                p.stack_limit = 2;
                p.twos = -8;
            }
            // Prefer a complete playable row. Reward 2-led straights, a
            // ten before a straight, and small pairs. Save surplus tens
            // for the hand, where L10 separates them into single clears.
            "deep" => {
                p.stack_limit = 16;
                p.twos = -8;
                p.run = 5;
                p.split_ten = 12;
                p.low_match = 5;
                p.shape = 8;
            }
            _ => panic!("unknown plan {name}"),
        }
        p
    }

    /// Keep a stable tie-breaking order for every configuration.
    fn arrange(self, hand: &[Card], open: &[Card], n: usize) -> Vec<Card> {
        let mut pool: Vec<_> = hand.iter().chain(open).copied().collect();
        pool.sort_by_key(|c| reserve_value(c.rank));
        if self
            == (Self {
                stack_limit: self.stack_limit,
                ..Self::DEFAULT
            })
        {
            return pool[pool.len() - n..].to_vec();
        }
        let mut best = (i32::MIN, Vec::new());
        fn visit(pool: &[Card], n: usize, prefix: &mut Vec<Card>, f: &mut impl FnMut(&[Card])) {
            if prefix.len() == n {
                f(prefix);
                return;
            }
            for i in 0..=pool.len() - (n - prefix.len()) {
                prefix.push(pool[i]);
                visit(&pool[i + 1..], n, prefix, f);
                prefix.pop();
            }
        }
        visit(&pool, n, &mut Vec::with_capacity(n), &mut |row| {
            let mut score = 0;
            let mut counts = [0u8; 15];
            for c in row {
                let r = u8::from(c.rank) as usize;
                counts[r] += 1;
                score += self.prior
                    * match r {
                        10 => 16,
                        2 => 15,
                        _ => r as i32,
                    };
                if open.contains(c) {
                    score += self.keep_known_private;
                }
                if r >= 13 {
                    score += self.court;
                }
                if r == 14 {
                    score += self.ace;
                }
                if r == 10 {
                    score += self.tens;
                }
                if r == 2 {
                    score += self.twos;
                }
                if counts[r] >= 2 {
                    score += self.pair;
                    if r == 10 {
                        score -= self.split_ten;
                    }
                    if (3..=9).contains(&r) {
                        score += self.low_match;
                    }
                }
                if counts[r] >= 2 && r < 8 {
                    score += self.low_pairs;
                }
            }
            let runs = run_score(&counts);
            score += self.run * runs;
            if self.shape != 0 && runs > 0 {
                score += if counts[2] > 0 && counts[3] > 0 && counts[4] > 0 {
                    self.shape
                } else if counts[10] > 0 || n == 3 {
                    self.shape / 2
                } else {
                    0
                };
            }
            if self.straight_hand != 0 {
                let mut h = [0; 15];
                for c in pool.iter().filter(|c| !row.contains(c)) {
                    h[u8::from(c.rank) as usize] += 1;
                }
                score += self.straight_hand * run_score(&h);
            }
            if score >= best.0 {
                best.0 = score;
                best.1.clear();
                best.1.extend_from_slice(row);
            }
        });
        best.1
    }
}
fn run_score(counts: &[u8; 15]) -> i32 {
    (2..=12)
        .filter(|&i| !(8..=10).contains(&i) && counts[i..i + 3].iter().all(|&x| x > 0))
        .count() as i32
}

pub fn policy(name: &str, seat: usize) -> CapacityGuard {
    let version = match name {
        "l8" => Capacity::DenseRun,
        "l9" => Capacity::SeparateTens,
        _ => Capacity::ExtendedProof,
    };
    CapacityGuard::new(
        [0x277f_c9f1_7af6_df08, 0xf932_61a0_71a9_f4eb][seat],
        version,
    )
}

/// Use the ordinary legal single-seat setup operations on each seat. The
/// adapter maps seat 1 to 0 temporarily and restores independent memories.
pub fn fixture(seed: u64, size: u8, names: [&str; 2]) -> (Game, [usize; 2]) {
    fixture_with(seed, size, names, [&mut |_, _, row| row, &mut |_, _, row| row])
}

/// As `fixture`, with each seat's final face-up row chosen by its `pick`.
pub fn fixture_with(seed: u64, size: u8, names: [&str; 2], pick: [RowChoice<'_>; 2]) -> (Game, [usize; 2]) {
    assert!(matches!(size, 3 | 4));
    let [pick0, pick1] = pick;
    let mut pick = [Some(pick0), Some(pick1)];
    let n = usize::from(size);
    let mut game = Game::raw_deal(seed, crate::RuleSet::House, crate::DealSize::new(size).unwrap());
    let mut draws = [0, 0];
    for seat in 0..2 {
        let plan = Plan::from_name(names[seat], n);
        if seat == 1 {
            game.players.swap(0, 1);
        }
        let memory = std::mem::take(&mut game.memory);
        game.setup_stacked = false;
        draws[seat] = arrange_seat_with(&mut game, plan, n, |_, _| {}, pick[seat].take().unwrap());
        let known = game.card_knowledge(1).unwrap().known_opponent_hand;
        game.memory = memory;
        game.memory.picked_up(seat, &known);
        if seat == 1 {
            game.players.swap(0, 1);
        }
    }
    game.start();
    (game, draws)
}

/// A replacement for the plan's choice of face-up row: given the final hand
/// and open cards (after stacking) and the plan's own row, return `n` of
/// those cards for the face-up row.
pub type RowChoice<'a> = &'a mut dyn FnMut(&[Card], &[Card], Vec<Card>) -> Vec<Card>;

/// Shared by the bot and the player's animated setup. Decide from the
/// current hand and row only, including the last refill once it has landed.
pub(crate) fn next_stack(game: &Game) -> Option<crate::SetupStep> {
    use crate::SetupStep::{Stack, Swap};
    let p = &game.players[0];
    if game.stock.is_empty() || p.hand.is_empty() { return None; }
    for (hand, card) in p.hand.iter().enumerate() {
        if let Some(open) = p.open.iter().position(|o| o.rank == card.rank) {
            return Some(Stack { hand, seat: 0, open });
        }
    }
    if let Some(hand) = p.hand.iter().enumerate()
        .position(|(i, c)| p.hand[..i].iter().any(|o| o.rank == c.rank)) {
        let open = (0..p.open.len()).find(|&j| game.can_swap_open(j))?;
        return Some(Swap { hand, open });
    }
    // Keep the bot's existing tie-break. A manual stack can also leave
    // the only swappable base to the left of its matching pile.
    let open = (0..p.open.len()).find(|&j| {
        game.can_swap_open(j) && p.open[..j].iter().any(|o| o.rank == p.open[j].rank)
    }).or_else(|| (0..p.open.len()).find(|&j| {
        game.can_swap_open(j) && p.open[j + 1..].iter().any(|o| o.rank == p.open[j].rank)
    }))?;
    Some(Swap { hand: 0, open })
}

fn stack_and_return(game: &mut Game, limit: usize,
    mut show: impl FnMut(&Game, super::HardSetupChange)) -> usize {
    use super::HardSetupChange::{Swap, Stack, Return};
    let mut draws = 0;
    while draws < limit {
        match next_stack(game) {
            Some(crate::SetupStep::Stack { hand, seat, open }) => {
                assert!(game.stack_open(hand, seat, open));
                show(game, Stack { inserted: open + 1 });
                draws += 1;
            }
            Some(crate::SetupStep::Swap { hand, open }) => {
                assert!(game.swap_open(hand, open));
                show(game, Swap { at: open });
            }
            _ => break,
        }
    }
    while let Some(i) = (0..game.players[0].open.len()).find(|&i| game.can_return_setup_extra(i)) {
        let count = game.setup_extra_range(i).unwrap().len();
        assert!(game.return_setup_extra(i));
        show(game, Return { from: i, count });
    }
    draws
}

/// As `arrange_seat`, with the final face-up row chosen by `pick`. Stacking
/// and returns follow the plan unchanged.
pub(super) fn arrange_seat_with(
    game: &mut Game, plan: Plan, n: usize, mut show: impl FnMut(&Game, super::HardSetupChange),
    pick: RowChoice<'_>,
) -> usize {
    use super::HardSetupChange::{Swap, Sort};
    let draws = stack_and_return(game, plan.stack_limit, &mut show);
    let p = &game.players[0];
    let mut ordered: Vec<_> = p.hand.iter().chain(&p.open).copied().collect();
    ordered.sort_by_key(|c| reserve_value(c.rank));
    let mut row = pick(&p.hand, &p.open, plan.arrange(&p.hand, &p.open, n));
    assert!(row.len() == n && row.iter().all(|c| ordered.contains(c)), "a face-up row from the seat's own cards");
    row.sort_by_key(|c| ordered.iter().position(|x| x == c));
    for j in 0..n {
        let p = &game.players[0];
        if row.contains(&p.open[j]) {
            continue;
        }
        let i = p.hand.iter().position(|c| row.contains(c)).unwrap();
        assert!(game.swap_open(i, j));
        show(game, Swap { at: j });
    }
    let before_order = game.players[0].open.clone();
    let p = &mut game.players[0];
    p.hand.sort_by_key(|c| ordered.iter().position(|x| x == c));
    p.open.sort_by_key(|c| ordered.iter().position(|x| x == c));
    assert_eq!(p.open, row);
    assert_eq!(p.hand.len(), n + draws);
    if before_order != p.open { show(game, Sort); }
    draws
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bot::Bot, Rank};
    #[test]
    fn auto_draw_finds_the_lone_seven_on_either_side_of_a_manual_stack() {
        for target in [0, 1] {
            let mut game = Game::with_rules(603, RuleSet::House, DealSize::new(2).unwrap());
            assert!(game.stack_open(0, 0, target));
            assert_eq!(game.auto_draw_setup(), Some(1));
            assert!(game.players[0].open.is_empty());
            assert_eq!(game.players[0].hand.len(), 6);
        }
    }

    #[test]
    fn auto_draw_matches_deep_before_reserve_selection() {
        let mut chained = false;
        for n in [3, 4] {
            for seed in 0..100 {
                let mut human = Game::with_rules(seed, RuleSet::House, DealSize::new(n).unwrap());
                let mut bot = human.clone();
                let draws = arrange_seat_with(&mut bot, Plan::from_name("deep", n as usize),
                    n as usize, |_, _| {}, &mut |_, _, row| row);
                chained |= draws > 1;
                assert_eq!(human.auto_draw_setup(), Some(draws));
                assert_eq!(human.stock, bot.stock);
                let p = &bot.players[0];
                assert!(p.hand.iter().chain(&p.open).all(|c| human.players[0].hand.contains(c)));
            }
        }
        assert!(chained);
    }

    #[test]
    fn legacy_membership_and_opening_memory() {
        for n in [3, 4] {
            for seed in 0..256 {
                let size = DealSize::new(n).unwrap();
                let mut expected = Game::with_observed_setup(seed, RuleSet::House, size);
                let mut movable = expected.players[0].hand.clone();
                let mut public = expected.players[0].open.clone();
                movable.extend_from_slice(&public);
                movable.sort_by_key(|c| reserve_value(c.rank));
                let row = movable.split_off(n as usize);
                public.retain(|c| !row.contains(c));
                expected.memory.picked_up(0, &public);
                expected.players[0].open = row;
                expected.players[0].hand = movable;
                expected.start();
                let (actual, draws) = fixture(seed, n, ["l10", "l9"]);
                assert_eq!(draws, [0, 0]);
                assert_eq!(
                    (actual.rng, actual.turn, actual.forced_lead),
                    (expected.rng, expected.turn, expected.forced_lead)
                );
                assert_eq!(actual.stock, expected.stock);
                for i in [0, 1] {
                    assert_eq!(actual.players[i].hand, expected.players[i].hand);
                    assert_eq!(actual.players[i].open, expected.players[i].open);
                    assert_eq!(actual.players[i].hidden, expected.players[i].hidden);
                    assert_eq!(actual.card_knowledge(i), expected.card_knowledge(i));
                }
            }
        }
    }

    #[test]
    fn stacks_and_memory_both_seats() {
        for n in [3, 4] {
            for seed in 0..512 {
                let unarranged = Game::raw_deal(seed, RuleSet::House, DealSize::new(n).unwrap());
                let (g, draws) = fixture(seed, n, ["all", "two"]);
                assert!(draws[0] <= 16 && draws[1] <= 2);
                assert_eq!(
                    g.stock.len() + draws.iter().sum::<usize>(),
                    unarranged.stock.len()
                );
                let mut deck = g.stock.clone();
                let mut first = None;
                for i in [0, 1] {
                    let p = &g.players[i];
                    assert_eq!(p.open.len(), n as usize);
                    assert_eq!(p.hidden, unarranged.players[i].hidden);
                    assert_eq!(p.hand.len(), n as usize + draws[i]);
                    deck.extend(p.open.iter().chain(&p.hand).chain(&p.hidden).copied());
                    let k = g.card_knowledge(1 - i).unwrap();
                    for c in &k.known_opponent_hand {
                        assert!(p.hand.contains(c));
                        assert!(!k.unknown.contains(c));
                    }
                    assert!(k.known_opponent_hand.windows(2).all(|p| p[0] != p[1]));
                    for c in &unarranged.players[i].open {
                        assert!(p.open.contains(c) || k.known_opponent_hand.contains(c));
                    }
                    assert_eq!(
                        k.unknown.len(),
                        g.stock.len() + 2 * n as usize + k.unknown_opponent_hand
                    );
                    first = first
                        .into_iter()
                        .chain(
                            p.hand
                                .iter()
                                .filter(|c| c.rank != Rank::Two)
                                .map(|c| (c.rank, i)),
                        )
                        .min();
                }
                deck.sort_by_key(|c| c.deck_index());
                assert_eq!(deck, Card::deck().collect::<Vec<_>>());
                assert_eq!(first, Some((g.forced_lead.unwrap(), g.turn)));
                assert!(g.setup_extras.is_empty());
            }
        }
    }

    #[test]
    fn observed_draws_do_not_leak() {
        let mut g = (0..10000)
            .map(|seed| Game::raw_deal(seed, RuleSet::House, DealSize::STANDARD))
            .find(|g| g.players[0].hand[0].rank == g.players[0].open[0].rank)
            .unwrap();
        let card = g.players[0].hand[0];
        let drawn = *g.stock.last().unwrap();
        assert!(g.stack_open(0, 0, 0));
        assert!(g.return_setup_extra(1));
        assert_eq!(g.card_knowledge(1).unwrap().known_opponent_hand, vec![card]);
        assert!(g.card_knowledge(1).unwrap().unknown.contains(&drawn));
    }

    #[test]
    fn move_is_the_archived_l10() {
        for name in [
            "one", "two", "reorder", "deep", "all", "pairs", "runs", "mixed",
        ] {
            for n in [3, 4] {
                let (mut g, _) = fixture(117, n, [name, name]);
                let mut a = [policy(name, 0), policy(name, 1)];
                let mut b = [policy("l10", 0), policy("l10", 1)];
                for _ in 0..512 {
                    if g.is_finished() {
                        break;
                    }
                    let v = g.observation();
                    let choice = a[g.turn].choose(&v);
                    assert_eq!(choice, b[g.turn].choose(&v));
                    assert!(g.apply_action(&choice.unwrap()));
                }
            }
        }
    }

    #[test]
    fn reset_is_between_seven_and_eight() {
        use crate::Suit;
        for n in [3, 4] {
            let cards = |ranks: &[u8]| {
                ranks
                    .iter()
                    .map(|&r| Card::new(Rank::try_from(r).unwrap(), Suit::Hearts))
                    .collect::<Vec<_>>()
            };
            let row = cards(&[2, 10, 14, 13][..n]);
            for threshold in [7, 8] {
                let hand = cards(&[threshold, 3, 4, 5][..n]);
                let candidate = Plan::from_name("reorder", n).arrange(&hand, &row, n);
                assert_eq!(candidate.contains(&row[0]), threshold == 7);
                assert_eq!(candidate.contains(&hand[0]), threshold == 8);
                assert!(candidate.contains(&row[1]));
                assert!(Plan::from_name("two", n)
                    .arrange(&hand, &row, n)
                    .contains(&row[0]));
            }
        }
    }

    #[test]
    fn deep_supports_both_sizes_and_preserves_surplus_clears() {
        use crate::Suit;
        let hand = |ranks: &[u8], suit| {
            ranks
                .iter()
                .map(|&r| Card::new(Rank::try_from(r).unwrap(), suit))
                .collect::<Vec<_>>()
        };
        let row = |a: &[u8], b: &[u8]| {
            Plan::from_name("deep", a.len())
                .arrange(&hand(a, Suit::Hearts), &hand(b, Suit::Spades), a.len())
                .iter()
                .map(|c| u8::from(c.rank))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(&[10, 12, 11], &[10, 13, 14]), vec![12, 13, 14]);
        assert_eq!(
            row(&[10, 12, 11, 8], &[10, 13, 14, 9]),
            vec![12, 13, 14, 10]
        );
        assert_eq!(row(&[2, 3, 4], &[5, 6, 8]), vec![3, 4, 2]);
        assert_eq!(row(&[10, 12, 8], &[10, 13, 6]), vec![12, 13, 10]);
        assert_eq!(row(&[9, 7, 5], &[7, 3, 4]), vec![7, 7, 9]);
    }

    #[test]
    fn legal_run_score() {
        for (r, expected) in [
            ([2, 3, 4], 1),
            ([8, 9, 10], 0),
            ([9, 11, 12], 0),
            ([11, 12, 13], 1),
            ([12, 13, 14], 1),
        ] {
            let mut c = [0; 15];
            for i in r {
                c[i] += 1;
            }
            assert_eq!(run_score(&c), expected);
        }
    }
}
