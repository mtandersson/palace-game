//! Experimental information-set table for House clear epochs. Not used by L13 or C3.
use crate::bot::{Action, Observation, Phase, PublicEvent};
use crate::{Card, DealSize, Game, Player, Rank, RuleSet, Suit};
use std::collections::{BTreeSet, VecDeque};

pub const MAGIC: [u8; 8] = *b"POV5V001";
const KEY_LEN: usize = 9;
pub const ROW_LEN: usize = KEY_LEN + 3;
pub const POINT: u16 = 32767;
const HAND_BIT: u8 = 0x10;
const PASS: u8 = 0x20;

/// Transparent model: clear just created this exact live-card complement.
/// Suit names within each rank are immaterial; individual cards stay distinct.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ObsKey([u8; KEY_LEN]);

fn ranks(cards: &[Card]) -> u32 {
    let mut rs = [0u8; 5];
    for (i, c) in cards.iter().enumerate() {
        rs[i] = c.rank.into();
    }
    rs.sort_unstable_by(|a, b| b.cmp(a));
    rs.iter()
        .take(cards.len())
        .fold(0, |acc, &r| (acc << 4) | u32::from(r))
}

fn unpack(mut n: u32) -> Vec<Rank> {
    let mut v = Vec::new();
    while n > 0 {
        v.push(Rank::try_from((n & 15) as u8).expect("canonical rank"));
        n >>= 4;
    }
    v
}

fn make_key(
    live: u32,
    hand: u32,
    known: u32,
    own_hidden: usize,
    opp_hidden: usize,
    opp_unknown: usize,
) -> ObsKey {
    let [a, b, c, zero] = live.to_le_bytes();
    assert_eq!(zero, 0);
    let [d, e] = u16::try_from(hand).unwrap().to_le_bytes();
    let [f, g] = u16::try_from(known).unwrap().to_le_bytes();
    let [h, i] = ((own_hidden | (opp_hidden << 3) | (opp_unknown << 6)) as u16).to_le_bytes();
    ObsKey([a, b, c, d, e, f, g, h, i])
}

fn live_order(rank: u32) -> [u8; 3] {
    let [a, b, c, _] = rank.to_le_bytes();
    [a, b, c]
}
impl ObsKey {
    fn live(self) -> u32 {
        u32::from_le_bytes([self.0[0], self.0[1], self.0[2], 0])
    }
    fn shape(self) -> u16 {
        u16::from_le_bytes([self.0[7], self.0[8]])
    }
    fn hash(self) -> u64 {
        self.0.iter().fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        })
    }

    /// The same codec is the entry point for live Observations and offline fixtures.
    pub fn from_observation(v: &Observation) -> Option<Self> {
        if v.rules != RuleSet::House
            || !matches!(v.phase, Phase::Play(_))
            || v.stock_count != 0
            || !v.pile.is_empty()
            || v.seat > 1
            || v.players.iter().any(|p| !p.open.is_empty())
            || v.legal_actions.is_empty()
            || !matches!(v.history.last(), Some(PublicEvent::Cleared { seat, count, .. }) if *seat == v.seat && *count > 0)
        {
            return None;
        }
        let k = &v.card_knowledge;
        if k.stock_count != 0
            || !k.pile.is_empty()
            || k.cleared.len() < 47
            || k.cleared.len() > 50
            || k.hidden_count != v.players.each_ref().map(|p| p.hidden_count)
            || v.own_hand.len() != v.players[v.seat].hand_count
            || k.known_opponent_hand.len() + k.unknown_opponent_hand
                != v.players[1 - v.seat].hand_count
        {
            return None;
        }
        let own_hidden = k.hidden_count[v.seat];
        let opp_hidden = k.hidden_count[1 - v.seat];
        if own_hidden + v.own_hand.len() == 0
            || opp_hidden + v.players[1 - v.seat].hand_count == 0
            || k.unknown.len() != own_hidden + opp_hidden + k.unknown_opponent_hand
            || (own_hidden + opp_hidden == 0 && k.unknown_opponent_hand != 0)
        {
            return None;
        }
        let live: Vec<_> = v
            .own_hand
            .iter()
            .chain(&k.known_opponent_hand)
            .chain(&k.unknown)
            .copied()
            .collect();
        if live.len() + k.cleared.len() != 52 {
            return None;
        }
        let mut ids = 0u64;
        for c in live.iter().chain(&k.cleared) {
            let bit = 1u64 << c.deck_index();
            if ids & bit != 0 {
                return None;
            }
            ids |= bit;
        }
        // House has no rank exclusions based on a public pickup/gamble.
        // For this conditional uniform model, any unknown card can occupy
        // any anonymous hidden/unknown hand slot.
        Some(make_key(
            ranks(&live),
            ranks(&v.own_hand),
            ranks(&k.known_opponent_hand),
            own_hidden,
            opp_hidden,
            k.unknown_opponent_hand,
        ))
    }
}

/// Encode the legal action against the acting player's own row. Ignore
/// ordering of unlike hand ranks; equal-rank identities keep relative order.
fn action_id(a: &Action, hand: &[Card]) -> Option<u8> {
    match a {
        Action::Play {
            from: crate::bot::VisibleZone::Hand,
            slots,
        } => {
            if hand.len() > 4 || slots.is_empty() {
                return None;
            }
            let mut permutation: Vec<_> = (0..hand.len()).collect();
            permutation.sort_unstable_by_key(|&i| (hand[i].rank, i));
            slots.iter().try_fold(0u8, |mask, i| {
                let j = permutation.iter().position(|k| k == i)?;
                Some(mask | 1 << j)
            })
        }
        Action::RevealBlind { slot } if *slot < 4 => Some(HAND_BIT + *slot as u8),
        Action::Pass => Some(PASS),
        _ => None,
    }
}

/// Fixed continuation model V1: shed lowest ranked legal play, preferring
/// greater group size on ties, otherwise first blind slot, pickup, or pass.
/// It receives no concealed identity, opponent hand, or repetition key.
fn continuation(menu: &[Action], own: &[Card]) -> Option<Action> {
    menu.iter()
        .filter_map(|a| {
            let Action::Play {
                from: crate::bot::VisibleZone::Hand,
                slots,
            } = a
            else {
                return None;
            };
            let low = slots.iter().map(|&i| own[i].rank).min()?;
            Some(((low, std::cmp::Reverse(slots.len()), action_id(a, own)?), a))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, a)| a)
        .cloned()
        .or_else(|| {
            menu.iter()
                .find(|a| {
                    matches!(
                        a,
                        Action::RevealBlind { slot: 0 } | Action::PickUp | Action::Pass
                    )
                })
                .cloned()
        })
}

pub struct Table {
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Lookup {
    /// Expected points in [0,2] in units of 1/32767. 0 is not "unknown".
    pub points: u16,
    /// Best single observable action, averaged across compatible worlds.
    pub action: Action,
}

fn cmp(key: ObsKey, other: ObsKey) -> std::cmp::Ordering {
    // First group sorted live-rank multisets; this makes checkpoints
    // disjoint and allows concatenation without merging all rows in RAM.
    live_order(key.live())
        .cmp(&live_order(other.live()))
        .then_with(|| key.hash().cmp(&other.hash()))
        .then_with(|| key.cmp(&other))
}
fn find_row(
    bytes: &[u8],
    key: ObsKey,
    compare: impl Fn(ObsKey, ObsKey) -> std::cmp::Ordering,
) -> Option<usize> {
    let mut lo = 0usize;
    let mut hi = bytes.len() / ROW_LEN;
    while lo < hi {
        let m = (lo + hi) / 2;
        let offset = m * ROW_LEN;
        let existing = ObsKey(bytes[offset..offset + KEY_LEN].try_into().ok()?);
        match compare(existing, key) {
            std::cmp::Ordering::Less => lo = m + 1,
            std::cmp::Ordering::Greater => hi = m,
            std::cmp::Ordering::Equal if existing == key => return Some(offset),
            std::cmp::Ordering::Equal => return None, // equality check even with corrupted comparator
        }
    }
    None
}

impl Table {
    pub fn open(bytes: Vec<u8>) -> Result<Self, &'static str> {
        if bytes.get(..MAGIC.len()) != Some(&MAGIC) {
            return Err("unsupported table/model");
        }
        let len = bytes.get(8..12).ok_or("truncated header")?;
        let rows = u32::from_le_bytes(len.try_into().unwrap()) as usize;
        let data = &bytes[12..];
        if data.len() % ROW_LEN != 0 || rows != data.len() / ROW_LEN {
            return Err("invalid length");
        }
        let mut prev = None;
        for row in data.chunks_exact(ROW_LEN) {
            let key = ObsKey(row[..KEY_LEN].try_into().unwrap());
            let value = u16::from_le_bytes([row[KEY_LEN], row[KEY_LEN + 1]]);
            if value > POINT * 2
                || !matches!(row[KEY_LEN+2], 1..=15 | 16..=19 | PASS)
                || prev.is_some_and(|p| cmp(p, key).is_ge())
            {
                return Err("invalid or duplicate row");
            }
            prev = Some(key);
        }
        Ok(Self { bytes })
    }

    pub fn rows(&self) -> usize {
        (self.bytes.len() - 12) / ROW_LEN
    }

    /// Actual experimental live adapter. Unknown/out of domain is None.
    /// No sampled rollout support is inferred beyond the model header.
    pub fn lookup(&self, v: &Observation) -> Option<Lookup> {
        let key = ObsKey::from_observation(v)?;
        let data = &self.bytes[12..];
        let i = find_row(data, key, cmp)? + KEY_LEN;
        let points = u16::from_le_bytes([data[i], data[i + 1]]);
        let id = data[i + 2];
        let action = v
            .legal_actions
            .iter()
            .find(|a| action_id(a, &v.own_hand) == Some(id))?
            .clone();
        Some(Lookup { points, action })
    }
}

/// Compute the *same* validated V1 root value/decision without a table.
/// For a controlled table-on/off comparison; both arms use the same policy.
pub fn evaluate_observation(v: &Observation) -> Option<Lookup> {
    let key = ObsKey::from_observation(v)?;
    let (points, id) = evaluate(key, &mut Stats::default());
    let action = v
        .legal_actions
        .iter()
        .find(|a| action_id(a, &v.own_hand) == Some(id))?
        .clone();
    Some(Lookup { points, action })
}

/// Every full allocation gives identities to remaining anonymous slots. The
/// unknown-opponent bag is in canonical order before assigning the entire
/// opposing hand order (known membership alone says nothing about order).
fn permutations(cards: &mut [Card], n: usize, f: &mut impl FnMut(&[Card])) {
    if n == cards.len() {
        f(cards);
        return;
    }
    for i in n..cards.len() {
        cards.swap(n, i);
        permutations(cards, n + 1, f);
        cards.swap(n, i);
    }
}

fn worlds(key: ObsKey, mut f: impl FnMut(Game)) {
    let d = key.0;
    let live_ranks = unpack(key.live());
    let live: Vec<_> = live_ranks
        .iter()
        .scan([0usize; Rank::COUNT], |n, r| {
            let suit = Suit::ALL[n[r.index()]];
            n[r.index()] += 1;
            Some(Card::new(*r, suit))
        })
        .collect();
    let discarded: Vec<_> = Card::deck().filter(|c| !live.contains(c)).collect();
    let mut remaining = live;
    let mut extract = |ranks: u32| -> Vec<Card> {
        unpack(ranks)
            .into_iter()
            .map(|rank| {
                let i = remaining.iter().position(|c| c.rank == rank).unwrap();
                remaining.remove(i)
            })
            .collect()
    };
    let own = extract(u32::from(u16::from_le_bytes([d[3], d[4]])));
    let known = extract(u32::from(u16::from_le_bytes([d[5], d[6]])));
    let hidden_own = usize::from(key.shape() & 7);
    let hidden_opp = usize::from((key.shape() >> 3) & 7);
    let opp_unknown = usize::from((key.shape() >> 6) & 7);
    permutations(&mut remaining, 0, &mut |rest| {
        let unknown_hand = &rest[..opp_unknown];
        if unknown_hand
            .windows(2)
            .any(|p| p[0].deck_index() > p[1].deck_index())
        {
            return;
        }
        let mut opp_hand: Vec<_> = known
            .iter()
            .copied()
            .chain(unknown_hand.iter().copied())
            .collect();
        let hidden = &rest[opp_unknown..];
        assert_eq!(hidden.len(), hidden_own + hidden_opp);
        permutations(&mut opp_hand, 0, &mut |opp| {
            let mut g = Game {
                players: [
                    Player {
                        hand: own.clone(),
                        open: Vec::new(),
                        hidden: hidden[..hidden_own].to_vec(),
                    },
                    Player {
                        hand: opp.to_vec(),
                        open: Vec::new(),
                        hidden: hidden[hidden_own..].to_vec(),
                    },
                ],
                stock: Vec::new(),
                pile: Vec::new(),
                turn: 0,
                winner: None,
                setup: false,
                last_card: None,
                rules: RuleSet::House,
                deal_size: DealSize::STANDARD,
                discarded: discarded.clone(),
                memory: Default::default(),
                setup_stacked: false,
                empty_slots: 0, setup_extras: Vec::new(),
                observer_setup: None,
                rng: 0,
                forced_lead: None,
                stock_relead: false,
                history: VecDeque::new(),
                repetitions: Default::default(),
            };
            g.memory.picked_up(1, &known);
            // After a clear, no position with the new complement occurred before.
            g.record_public(PublicEvent::Cleared {
                seat: 0,
                reason: crate::bot::ClearReason::Ten,
                count: 1,
            });
            g.record_endgame_position();
            f(g);
        });
    });
}

fn play_out(mut g: Game, action: &Action) -> (u32, usize) {
    // At most four physical cards, no refills, ordered pile/hidden slots,
    // a finite card partition and a finite side-to-act. By the engine's exact
    // history adjudicator a non-progressing cycle hits occurrence 3. No cap
    // or conversion of incomplete searches into remi.
    assert!(g.apply_action(action));
    let mut steps = 1;
    loop {
        if let Some(winner) = g.winner {
            return (if winner == 0 { 2 } else { 0 }, steps);
        }
        if g.is_draw() {
            return (1, steps);
        }
        let menu = g.legal_actions();
        let next =
            continuation(&menu, &g.players[g.turn].hand).expect("live menu has a policy action");
        assert!(g.apply_action(&next));
        steps += 1;
    }
}

#[derive(Debug, Default)]
pub struct Stats {
    pub keys: usize,
    pub worlds: usize,
    pub branches: usize,
    pub longest: usize,
    pub values: [usize; 4], // 0, exactly 1, exactly 2, fractional
    pub hidden_keys: usize,
    pub duplicate_rank_keys: usize,
}

fn evaluate(key: ObsKey, stats: &mut Stats) -> (u16, u8) {
    let mut totals: Option<Vec<(u8, u32)>> = None;
    let mut count = 0u32;
    worlds(key, |g| {
        let menu = g.legal_actions();
        assert!(!menu.is_empty());
        let mut ids: Vec<_> = menu
            .into_iter()
            .map(|a| (action_id(&a, &g.players[0].hand).expect("encodable"), a))
            .collect();
        ids.sort_unstable_by_key(|(id, _)| *id);
        let sums = totals.get_or_insert_with(|| ids.iter().map(|(id, _)| (*id, 0)).collect());
        assert_eq!(sums.len(), ids.len());
        for ((id, sum), (actual, a)) in sums.iter_mut().zip(ids.iter()) {
            assert_eq!(actual, id);
            let (points, steps) = play_out(g.clone(), a);
            *sum += points;
            stats.branches += 1;
            stats.longest = stats.longest.max(steps);
        }
        count += 1;
    });
    let (id, score) = totals
        .expect("at least one world")
        .into_iter()
        .max_by_key(|(id, s)| (*s, std::cmp::Reverse(*id)))
        .unwrap();
    stats.worlds += count as usize;
    let val = ((score * u32::from(POINT) + count / 2) / count) as u16;
    stats.values[match val {
        0 => 0,
        POINT => 1,
        x if x == POINT * 2 => 2,
        _ => 3,
    }] += 1;
    (val, id)
}

/// Sorted checkpoint descriptors for all physically obtainable 2–5 rank
/// multisets with at least one ordinary (non House-special) card.
pub fn rank_groups(max: usize) -> Vec<u32> {
    fn visit(min: usize, len: usize, cards: &mut Vec<Card>, groups: &mut Vec<u32>) {
        if cards.len() == len {
            if cards
                .iter()
                .any(|c| !matches!(c.rank, Rank::Two | Rank::Ten | Rank::Ace))
            {
                groups.push(ranks(cards));
            }
            return;
        }
        for r in min..Rank::COUNT {
            let rank = Rank::ALL[r];
            let n = cards.iter().rev().take_while(|c| c.rank == rank).count();
            if n == 4 {
                continue;
            }
            cards.push(Card::new(rank, Suit::ALL[n]));
            visit(r, len, cards, groups);
            cards.pop();
        }
    }
    assert!((2..=5).contains(&max));
    let mut groups = Vec::new();
    for n in 2..=max {
        visit(0, n, &mut Vec::new(), &mut groups);
    }
    groups.sort_unstable_by_key(|r| live_order(*r));
    groups
}

fn group_keys(live: u32) -> BTreeSet<ObsKey> {
    let rs = unpack(live);
    let cards: Vec<_> = rs
        .iter()
        .scan([0usize; Rank::COUNT], |n, r| {
            let c = Card::new(*r, Suit::ALL[n[r.index()]]);
            n[r.index()] += 1;
            Some(c)
        })
        .collect();
    let mut keys = BTreeSet::new();
    for mut cats in 0..5usize.pow(cards.len() as u32) {
        let mut counts = [0usize; 5];
        let mut own = Vec::new();
        let mut known = Vec::new();
        for &c in &cards {
            let i = cats % 5;
            cats /= 5;
            counts[i] += 1;
            if i == 0 {
                own.push(c);
            } else if i == 1 {
                known.push(c);
            }
        }
        let [own_n, known_n, unknown_n, our_hidden, their_hidden] = counts;
        if own_n + our_hidden == 0 || known_n + unknown_n + their_hidden == 0 {
            continue;
        }
        if our_hidden + their_hidden == 0 && unknown_n > 0 {
            continue;
        }
        keys.insert(make_key(
            live,
            ranks(&own),
            ranks(&known),
            our_hidden,
            their_hidden,
            unknown_n,
        ));
    }
    keys
}

#[cfg(test)]
fn keyset(max: usize) -> impl Iterator<Item = ObsKey> {
    rank_groups(max).into_iter().flat_map(group_keys)
}

/// Exactly one ordered shard. The caller must pass consecutive groups
/// from rank_groups(max); independent ranges concatenate canonically.
pub fn generate_rows(groups: &[u32]) -> (Vec<u8>, Stats) {
    assert!(groups
        .windows(2)
        .all(|p| live_order(p[0]) < live_order(p[1])));
    let mut bytes = Vec::new();
    let mut stats = Stats::default();
    for &live in groups {
        let mut keys: Vec<_> = group_keys(live).into_iter().collect();
        keys.sort_unstable_by(|k, l| cmp(*k, *l));
        let duplicate = unpack(live).windows(2).any(|p| p[0] == p[1]);
        for key in keys {
            stats.keys += 1;
            stats.hidden_keys += usize::from(key.shape() & 63 != 0);
            stats.duplicate_rank_keys += usize::from(duplicate);
            let (points, id) = evaluate(key, &mut stats);
            bytes.extend(key.0);
            bytes.extend(points.to_le_bytes());
            bytes.push(id);
        }
    }
    (bytes, stats)
}

impl Stats {
    pub fn fields(&self) -> [usize; 10] {
        [
            self.keys,
            self.worlds,
            self.branches,
            self.longest,
            self.values[0],
            self.values[1],
            self.values[2],
            self.values[3],
            self.hidden_keys,
            self.duplicate_rank_keys,
        ]
    }
    pub fn add_fields(&mut self, xs: [usize; 10]) {
        self.keys += xs[0];
        self.worlds += xs[1];
        self.branches += xs[2];
        self.longest = self.longest.max(xs[3]);
        for (i, total) in self.values.iter_mut().enumerate() {
            *total += xs[4 + i];
        }
        self.hidden_keys += xs[8];
        self.duplicate_rank_keys += xs[9];
    }
}

/// Convenient in-memory output for tests; the five-card CLI stays bounded
/// by one numbered shard and does not keep the combined table in RAM.
pub fn generate(max: usize) -> (Vec<u8>, Stats) {
    let (body, stats) = generate_rows(&rank_groups(max));
    let mut bytes = Vec::with_capacity(12 + body.len());
    bytes.extend(MAGIC);
    bytes.extend((stats.keys as u32).to_le_bytes());
    bytes.extend(body);
    (bytes, stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::VisibleZone;

    fn cards(rs: &[u8]) -> Vec<Card> {
        let mut copies = [0usize; 15];
        rs.iter()
            .map(|&r| {
                let c = Card::try_from((r, copies[r as usize] as u8)).unwrap();
                copies[r as usize] += 1;
                c
            })
            .collect()
    }
    fn key(live: &[u8], hand: &[u8], opp: &[u8], h0: usize, h1: usize, u: usize) -> ObsKey {
        make_key(
            ranks(&cards(live)),
            ranks(&cards(hand)),
            ranks(&cards(opp)),
            h0,
            h1,
            u,
        )
    }
    fn value(key: ObsKey) -> u16 {
        evaluate(key, &mut Stats::default()).0
    }

    #[test]
    fn widest_hidden_slot_and_rank_multiplicity_supported() {
        let k = key(&[3, 3, 3, 3, 9], &[], &[9], 4, 0, 0);
        let mut count = 0;
        worlds(k, |g| {
            let v = g.observation();
            assert_eq!(ObsKey::from_observation(&v), Some(k));
            assert!(v.legal_actions.contains(&Action::RevealBlind { slot: 3 }));
            let sorted: BTreeSet<_> = g.players[0].hidden.iter().map(|c| c.deck_index()).collect();
            assert_eq!(sorted.len(), 4);
            count += 1;
        });
        assert_eq!(count, 24);
        assert!(value(k) <= POINT * 2);
        let k2 = key(&[2, 3, 4, 5, 14], &[2, 3, 4, 5], &[14], 0, 0, 0);
        worlds(k2, |g| {
            let v = g.observation();
            assert_eq!(ObsKey::from_observation(&v), Some(k2));
            assert!(v.legal_actions.contains(&Action::Play {
                from: VisibleZone::Hand,
                slots: vec![0, 1, 2, 3]
            }));
            let hit = evaluate_observation(&v).unwrap();
            assert!(v.legal_actions.contains(&hit.action));
        });
        assert!(rank_groups(5).iter().all(|&r| {
            let cards = unpack(r);
            Rank::ALL
                .iter()
                .all(|k| cards.iter().filter(|x| *x == k).count() <= 4)
        }));
    }

    #[test]
    fn exact_endpoints_and_fractional_hidden_outcomes() {
        assert_eq!(value(key(&[3, 5], &[3], &[5], 0, 0, 0)), POINT * 2);
        // A last lone ace cannot win; passes to the opposing three.
        assert_eq!(value(key(&[3, 14], &[14], &[3], 0, 0, 0)), 0);
        // Sole hidden 3 wins, sole hidden ace loses; "1" need not mean
        // a certain draw. Genuine draw value, if reached, also scores one.
        assert_eq!(value(key(&[3, 14], &[], &[], 1, 1, 0)), POINT);
        let mut results = Vec::new();
        let k = key(&[3, 4, 14], &[], &[], 1, 2, 0);
        worlds(k, |g| {
            assert_eq!(ObsKey::from_observation(&g.observation()), Some(k));
            results.push(play_out(g, &Action::RevealBlind { slot: 0 }).0);
        });
        results.sort_unstable();
        assert_eq!(results, [0, 0, 2, 2, 2, 2]);
        assert_eq!(value(k), 43689); // 4/3, quantized at 1/32767.
    }

    #[test]
    fn complete_support_of_unseen_physical_slots_and_known_membership() {
        // The two sevens are different physical cards. One was publicly
        // retained by seat 1, the other may appear in any anonymous slot.
        let k = key(&[5, 7, 7, 8], &[], &[7], 2, 0, 1);
        let mut count = 0;
        let mut assignments = BTreeSet::new();
        worlds(k, |g| {
            count += 1;
            let v = g.observation();
            assert_eq!(ObsKey::from_observation(&v), Some(k));
            assert_eq!(
                v.legal_actions,
                [
                    Action::RevealBlind { slot: 0 },
                    Action::RevealBlind { slot: 1 }
                ]
            );
            assets(&g);
            assignments.insert(
                g.players[0]
                    .hidden
                    .iter()
                    .chain(&g.players[1].hand)
                    .map(CardDeckIndex::idx)
                    .collect::<Vec<_>>(),
            );
        });
        assert_eq!(count, 12); // 3! anonymous placements × 2 opposing hand orders.
        assert_eq!(assignments.len(), count);
        assert!(value(k) <= POINT * 2);
        assert_ne!(k, key(&[5, 7, 7, 8], &[], &[], 2, 0, 2));
    }

    fn assets(g: &Game) {
        let seen: BTreeSet<_> = g
            .players
            .iter()
            .flat_map(|p| p.hand.iter().chain(&p.hidden))
            .chain(&g.discarded)
            .map(CardDeckIndex::idx)
            .collect();
        assert_eq!(seen.len(), 52);
    }
    struct CardDeckIndex;
    impl CardDeckIndex {
        fn idx(c: &Card) -> usize {
            c.deck_index()
        }
    }

    #[test]
    fn suit_renaming_and_equal_rank_slot_order_commute_with_lookup_and_actual_policy() {
        let mut real = None;
        let k = key(&[4, 4, 5, 14], &[4, 4, 14], &[5], 0, 0, 0);
        worlds(k, |g| {
            if real.is_none() {
                real = Some(g);
            }
        });
        let g = real.unwrap();
        let v = g.observation();
        let (points, id) = evaluate(k, &mut Stats::default());
        let mut bytes = [
            MAGIC.as_slice(),
            &1u32.to_le_bytes(),
            &k.0,
            &points.to_le_bytes(),
            &[id],
        ]
        .concat();
        let table = Table::open(bytes.clone()).unwrap();
        let native = table.lookup(&v).unwrap();
        let mut other = g.clone();
        let remap =
            |c: Card| Card::new(c.rank, Suit::ALL[(c.suit.index() + c.rank.index() + 1) % 4]);
        for p in &mut other.players {
            p.hand = p.hand.iter().copied().map(remap).collect();
        }
        other.discarded = other.discarded.iter().copied().map(remap).collect();
        other.memory = Default::default();
        other.memory.picked_up(1, &other.players[1].hand);
        other.repetitions = Default::default();
        other.record_endgame_position();
        let ov = other.observation();
        let renamed = table.lookup(&ov).unwrap();
        assert_eq!(
            (renamed.points, &renamed.action),
            (native.points, &native.action)
        );
        assert_eq!(
            play_out(g.clone(), &native.action),
            play_out(other, &renamed.action)
        );

        let mut reordered = g.clone();
        reordered.players[0].hand.swap(1, 2); // different-rank relocation
        let rv = reordered.observation();
        let alternate = table.lookup(&rv).unwrap();
        let find_slots = |a: &Action, hand: &[Card]| {
            let Action::Play {
                from: VisibleZone::Hand,
                slots,
            } = a
            else {
                panic!()
            };
            let mut cards: Vec<_> = slots.iter().map(|&i| hand[i].deck_index()).collect();
            cards.sort_unstable();
            cards
        };
        assert_eq!(
            find_slots(&alternate.action, &rv.own_hand),
            find_slots(&native.action, &v.own_hand)
        );
        assert_eq!(
            play_out(g, &native.action),
            play_out(reordered, &alternate.action)
        );
        bytes[7] = 0;
        assert!(Table::open(bytes).is_err());
    }

    #[test]
    fn real_clear_starts_fresh_epoch_and_later_positions_are_unknown() {
        let k = key(&[3, 5, 8, 14], &[3], &[5], 1, 1, 0);
        let (points, id) = evaluate(k, &mut Stats::default());
        let mut some = None;
        worlds(k, |g| {
            if some.is_none() {
                some = Some(g)
            }
        });
        let mut g = some.unwrap();
        let ten = Card::new(Rank::Ten, Suit::Spades);
        let i = g.discarded.iter().position(|c| *c == ten).unwrap();
        g.discarded.remove(i);
        g.history.clear();
        g.repetitions = Default::default();
        g.players[0].hand.push(ten);
        g.record_endgame_position();
        assert!(ObsKey::from_observation(&g.observation()).is_none());
        assert!(g.play(&[1]));
        let table = Table::open(
            [
                MAGIC.as_slice(),
                &1u32.to_le_bytes(),
                &k.0,
                &points.to_le_bytes(),
                &[id],
            ]
            .concat(),
        )
        .unwrap();
        let actual = g.observation();
        assert_eq!(ObsKey::from_observation(&actual), Some(k));
        let result = table.lookup(&actual).unwrap();
        let direct = evaluate_observation(&actual).unwrap();
        assert_eq!(
            (result.points, &result.action),
            (direct.points, &direct.action)
        );
        assert!(g.apply_action(&result.action));
        assert!(table.lookup(&g.observation()).is_none());
    }

    #[test]
    fn lookup_checks_equality_even_under_collisions_and_invalid_bytes() {
        let a = key(&[3, 5], &[3], &[5], 0, 0, 0);
        let b = key(&[4, 5], &[4], &[5], 0, 0, 0);
        let c = key(&[6, 5], &[6], &[5], 0, 0, 0);
        let row = |k: ObsKey| [k.0.as_slice(), &[0, 0, 1]].concat();
        let (left, right) = if a < b { (a, b) } else { (b, a) };
        let collided = [row(left), row(right)].concat();
        let tie = |x: ObsKey, y: ObsKey| x.cmp(&y); // deliberately constant hash
        assert_eq!(find_row(&collided, left, tie), Some(0));
        assert_eq!(find_row(&collided, right, tie), Some(ROW_LEN));
        assert_eq!(find_row(&collided, c, tie), None);
        assert_eq!(
            find_row(&collided, c, |_, _| std::cmp::Ordering::Equal),
            None
        );
        let dupe = [MAGIC.as_slice(), &2u32.to_le_bytes(), &row(a), &row(a)].concat();
        assert!(Table::open(dupe).is_err());
    }

    #[test]
    fn no_clairvoyant_worldwise_move_choice_and_real_remi() {
        // Find an executable information set for which seeing the hidden
        // assignment would change the best root move. Our score must not
        // take this illegal value-of-perfect-information shortcut.
        let mut witness = None;
        let mut true_remi = None;
        for k in keyset(4) {
            if k.shape() & 63 == 0 {
                continue;
            }
            let mut observed = 0u32;
            let mut total = 0u32;
            worlds(k, |g| {
                observed += 1;
                let best = g
                    .legal_actions()
                    .iter()
                    .map(|a| play_out(g.clone(), a).0)
                    .max()
                    .unwrap();
                total += best;
                if true_remi.is_none() {
                    let a = continuation(&g.legal_actions(), &g.players[g.turn].hand).unwrap();
                    if play_out(g.clone(), &a).0 == 1 {
                        true_remi = Some((g, a));
                    }
                }
            });
            let illegally_informed = ((total * u32::from(POINT) + observed / 2) / observed) as u16;
            if illegally_informed > value(k) && witness.is_none() {
                witness = Some((k, value(k), illegally_informed));
            }
            if witness.is_some() && true_remi.is_some() {
                break;
            }
        }
        let (witness, honest, illegally_informed) = witness.expect("a hidden strategy fork exists");
        println!(
            "key={:02X?}, honest={honest}, clairvoyant={illegally_informed}",
            witness.0
        );
        let (g, a) = true_remi.expect("real endgame remi");
        assert!(g.winner.is_none() && !g.is_draw());
        assert_eq!(play_out(g, &a).0, 1);
    }

    #[test]
    #[ignore]
    fn five_width_live_spot_parity() {
        let path = std::env::var("PALACE_OBS_TABLE").expect("path to generated table");
        let table = Table::open(std::fs::read(path).unwrap()).unwrap();
        let five: Vec<_> = rank_groups(5).into_iter().filter(|n| *n > 0xffff).collect();
        let mut group_n = 0;
        let mut keys = 0;
        let mut worlds_checked = 0;
        let mut direct = 0;
        for (i, group) in five.iter().enumerate() {
            if i % 127 != 0 && i + 1 != five.len() {
                continue;
            }
            group_n += 1;
            for (j, key) in group_keys(*group).into_iter().enumerate() {
                keys += 1;
                let mut first = true;
                worlds(key, |g| {
                    let v = g.observation();
                    assert_eq!(ObsKey::from_observation(&v), Some(key));
                    let hit = table.lookup(&v).unwrap();
                    assert!(v.legal_actions.contains(&hit.action));
                    if first && j % 17 == 0 {
                        let calc = evaluate_observation(&v).unwrap();
                        assert_eq!((hit.points, &hit.action), (calc.points, &calc.action));
                        direct += 1;
                    }
                    worlds_checked += 1;
                    first = false;
                });
            }
        }
        println!("spot_group_n={group_n} spot_keys={keys} spot_worlds={worlds_checked} spot_direct={direct}");
    }

    #[test]
    #[ignore]
    fn exhaustive_five_deck_live_key_parity() {
        let path = std::env::var("PALACE_OBS_TABLE").expect("path to generated table");
        let table = Table::open(std::fs::read(path).unwrap()).unwrap();
        let mut n = 0;
        for key in keyset(5) {
            worlds(key, |g| {
                // Both offline producer and live adapter must agree on every
                // structural observation, not just on a sampled hash.
                let v = g.observation();
                assert_eq!(ObsKey::from_observation(&v), Some(key));
                assert!(table.lookup(&v).is_some());
                n += 1;
            });
        }
        println!("parity_worlds={n}");
    }

    #[test]
    fn exhaustive_small_deck_live_keys_match_canonical_generator() {
        let (bytes, stats) = generate(2);
        let table = Table::open(bytes).unwrap();
        assert!(stats.values[0] > 0 && stats.values[2] > 0 && stats.hidden_keys > 0);
        assert!(table.rows() > 100);
        for k in keyset(2) {
            worlds(k, |g| {
                let v = g.observation();
                assert_eq!(ObsKey::from_observation(&v), Some(k));
                assert!(table.lookup(&v).is_some());
            });
        }
    }
}
