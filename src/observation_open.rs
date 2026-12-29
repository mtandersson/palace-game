//! Experimental expected-point table with ordered public face-up reserves
//! and anonymous face-down slots. Fixed observation-only continuation; not
//! perfect-information search.
use crate::bot::{Action, Observation, Phase, PublicEvent, VisibleZone};
use crate::{Card, DealSize, Game, Player, Rank, RuleSet, Suit, Zone};
use std::collections::BTreeSet;

/// First bytes of a table file. Rows look alike under both rule sets, so
/// this is what keeps a House table from answering a Standard position.
pub const fn magic(rules: RuleSet) -> [u8; 8] {
    match rules {
        RuleSet::Standard => *b"POSTD001",
        RuleSet::House => *b"POVOR001",
    }
}
fn rules_of(signature: &[u8]) -> Option<RuleSet> {
    [RuleSet::Standard, RuleSet::House].into_iter().find(|&rules| signature == magic(rules))
}
pub const KEY_LEN: usize = 9;
pub const ROW_LEN: usize = KEY_LEN + 3;
pub const POINT: u16 = 32767;
const BLIND: u8 = 32;
const PASS: u8 = 64;
const MAX_LIVE: usize = 6;

/// Six four-bit live ranks; six visible ranks, tagged by four lengths;
/// three anonymous counts. Hand zones are multisets, open rows ordered.
/// Suit identities normalize by rank-bijection, never by sorting open slots.
/// Only the bytes are stored in a table; its signature implies the rules.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ObsKey {
    rules: RuleSet,
    bytes: [u8; KEY_LEN],
}

fn digits(p: u32) -> Vec<Rank> {
    let mut out = Vec::new();
    let mut v = p;
    while v != 0 {
        out.push(Rank::try_from((v & 15) as u8).unwrap());
        v >>= 4;
    }
    out
}
fn ranks(cards: &[Card], ordered: bool) -> Vec<Rank> {
    let mut out: Vec<_> = cards.iter().map(|c| c.rank).collect();
    if !ordered {
        out.sort_unstable();
    }
    out
}
fn pack(ranks: impl IntoIterator<Item = Rank>) -> u32 {
    ranks.into_iter().enumerate().fold(0, |v, (i, r)| v | ((u8::from(r) as u32) << (4 * i)))
}
fn low24(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], 0])
}
fn key(rules: RuleSet, live: u32, cards: [&[Card]; 4], hidden: [usize; 2], unknown: usize) -> ObsKey {
    let visible = pack(cards.into_iter().enumerate().flat_map(|(i, c)| ranks(c, i >= 2)));
    let fields = cards.map(<[Card]>::len).into_iter().chain(hidden).chain([unknown]);
    let shape = fields.enumerate().fold(0u32, |v, (i, n)| v | ((n as u32) << (3 * i)));
    let mut bytes = [0; KEY_LEN];
    bytes[..3].copy_from_slice(&live.to_le_bytes()[..3]);
    bytes[3..6].copy_from_slice(&visible.to_le_bytes()[..3]);
    bytes[6..].copy_from_slice(&shape.to_le_bytes()[..3]);
    ObsKey { rules, bytes }
}
impl ObsKey {
    fn live(self) -> u32 {
        low24(&self.bytes)
    }
    fn sizes(self) -> [usize; 7] {
        let v = low24(&self.bytes[6..]);
        std::array::from_fn(|i| ((v >> (3 * i)) & 7) as usize)
    }
    fn compatible_with(self, start: usize) -> bool {
        let [_, _, a, b, x, y, _] = self.sizes();
        x <= start && y <= start && (a == 0 || x == start && a <= start) && (b == 0 || y == start && b <= start)
    }
    fn structurally_valid(self) -> bool {
        let [h, k, a, b, x, y, u] = self.sizes();
        let [live, shown] = [self.live(), low24(&self.bytes[3..6])];
        let count = h + k + a + b + x + y + u;
        if !(2..=MAX_LIVE).contains(&count) || low24(&self.bytes[6..]) >> 21 != 0 || !valid_shape(h, k, a, b, x, y, u) {
            return false;
        }
        let mut inventory = [0u8; 15];
        let mut seen_ordinary = false;
        for i in 0..count {
            let r = ((live >> (4 * i)) & 15) as usize;
            if !(2..=14).contains(&r) || i > 0 && (live >> (4 * (i - 1))) & 15 > r as u32 {
                return false;
            }
            inventory[r] += 1;
            if inventory[r] > 4 {
                return false;
            }
            seen_ordinary |= !matches!(r, 2 | 10 | 14);
        }
        let visible = h + k + a + b;
        if live >> (4 * count) != 0 || shown >> (4 * visible) != 0 || (self.rules == RuleSet::House && !seen_ordinary) {
            return false;
        }
        for i in 0..visible {
            let r = ((shown >> (4 * i)) & 15) as usize;
            if !(2..=14).contains(&r) || inventory[r] == 0 {
                return false;
            }
            if ((0 < i && i < h) || (h < i && i < h + k)) && (shown >> (4 * (i - 1))) & 15 > r as u32 {
                return false;
            }
            inventory[r] -= 1;
        }
        true
    }
    fn hash(self) -> u64 {
        self.bytes.into_iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
    }
    fn compare(self, other: Self) -> std::cmp::Ordering {
        self.bytes[..3].cmp(&other.bytes[..3]).then_with(|| self.hash().cmp(&other.hash())).then_with(|| self.cmp(&other))
    }
    /// True if the anonymous counts and public reserve rows could have come
    /// from a shared deal size. Blind cards cannot be used before own open
    /// row empties; therefore an open row implies all original blind slots.
    pub fn from_observation(v: &Observation) -> Option<Self> {
        if v.seat > 1
            || v.stock_count != 0
            || !v.pile.is_empty()
            || v.winner.is_some()
            || v.legal_actions.is_empty()
            || !matches!(v.history.last(), Some(PublicEvent::Cleared { seat, count, ..}) if *seat == v.seat && *count>0)
        {
            return None;
        }
        let own = &v.players[v.seat];
        let opp = &v.players[1 - v.seat];
        let k = &v.card_knowledge;
        if v.rules == RuleSet::Standard
            && (own.hidden_count > 3
                || opp.hidden_count > 3
                || (!own.open.is_empty() && own.hidden_count != 3)
                || (!opp.open.is_empty() && opp.hidden_count != 3)
                || k.has_restricted_unknown_hand())
        {
            return None;
        }
        if k.stock_count != 0
            || !k.pile.is_empty()
            || !(52 - MAX_LIVE..=50).contains(&k.cleared.len())
            || v.discarded_count != k.cleared.len()
            || k.hidden_count != v.players.each_ref().map(|p| p.hidden_count)
            || v.own_hand.len() != own.hand_count
            || k.known_opponent_hand.len() + k.unknown_opponent_hand != opp.hand_count
            || k.unknown.len() != own.hidden_count + opp.hidden_count + k.unknown_opponent_hand
            || !valid_shape(
                v.own_hand.len(),
                k.known_opponent_hand.len(),
                own.open.len(),
                opp.open.len(),
                own.hidden_count,
                opp.hidden_count,
                k.unknown_opponent_hand,
            )
        {
            return None;
        }
        let zone = if own.hand_count != 0 {
            Zone::Hand
        } else if !own.open.is_empty() {
            Zone::Open
        } else {
            Zone::Hidden
        };
        if v.phase != Phase::Play(zone) {
            return None;
        }
        if !v.accounts_for_deck() {
            return None;
        }
        let live: Vec<_> =
            v.own_hand.iter().chain(&k.known_opponent_hand).chain(&own.open).chain(&opp.open).chain(&k.unknown).copied().collect();
        Some(key(
            v.rules,
            pack(ranks(&live, false)),
            [&v.own_hand, &k.known_opponent_hand, &own.open, &opp.open],
            [own.hidden_count, opp.hidden_count],
            k.unknown_opponent_hand,
        ))
    }
}
fn valid_shape(h: usize, k: usize, a: usize, b: usize, x: usize, y: usize, u: usize) -> bool {
    h + a + x > 0
        && k + b + y + u > 0
        && (x + y > 0 || u == 0)
        && DealSize::ALL
            .into_iter()
            .map(DealSize::get)
            .any(|n| x <= n && y <= n && (a == 0 || x == n && a <= n) && (b == 0 || y == n && b <= n))
}

fn permutation(cards: &mut [Card], n: usize, f: &mut impl FnMut(&[Card])) {
    if n == cards.len() {
        f(cards);
        return;
    }
    for i in n..cards.len() {
        cards.swap(n, i);
        permutation(cards, n + 1, f);
        cards.swap(n, i);
    }
}

fn action_id(a: &Action, hand: &[Card], open: &[Card]) -> Option<u8> {
    match a {
        Action::Play { from, slots } if !slots.is_empty() => {
            let row = if *from == VisibleZone::Hand { hand } else { open };
            if row.len() >= MAX_LIVE {
                return None;
            }
            let mut permutation: Vec<_> = (0..row.len()).collect();
            // Own hand follows the previous schema. Public open indices are
            // kept in their actual left-to-right order.
            if *from == VisibleZone::Hand {
                permutation.sort_unstable_by_key(|&i| (row[i].rank, i));
            }
            slots.iter().try_fold(0u8, |mask, i| {
                let j = permutation.iter().position(|k| k == i)?;
                Some(mask | 1 << j)
            })
        }
        Action::RevealBlind { slot } if *slot < MAX_LIVE - 1 => Some(BLIND + *slot as u8),
        Action::Pass => Some(PASS),
        _ => None,
    }
}

/// Identical weak-play continuation in the old hand-only domain. For an
/// open row, choose the lowest legal rank, then largest group, then public
/// slot mask. No branch reads a concealed card to decide this action.
fn continuation(menu: &[Action], hand: &[Card], open: &[Card]) -> Option<Action> {
    menu.iter()
        .filter_map(|a| {
            let Action::Play { from, slots } = a else { return None };
            let row = if *from == VisibleZone::Hand { hand } else { open };
            let low = slots.iter().map(|&i| row[i].rank).min()?;
            Some(((low, std::cmp::Reverse(slots.len()), action_id(a, hand, open)?), a))
        })
        .min_by_key(|(k, _)| *k)
        .map(|(_, a)| a.clone())
        .or_else(|| menu.iter().find(|a| matches!(a, Action::RevealBlind { slot: 0 } | Action::PickUp | Action::Pass)).cloned())
}

fn worlds(k: ObsKey, mut f: impl FnMut(Game)) {
    let mut physical: Vec<Card> = digits(k.live())
        .iter()
        .scan([0usize; Rank::COUNT], |n, r| {
            let card = Card::new(*r, Suit::ALL[n[r.index()]]);
            n[r.index()] += 1;
            Some(card)
        })
        .collect();
    let discarded: Vec<_> = Card::deck().filter(|c| !physical.contains(c)).collect();
    let sizes = k.sizes();
    let visible = digits(low24(&k.bytes[3..6]));
    let mut offset = 0;
    let [own, known, open_own, open_opp] = std::array::from_fn(|i| {
        let from = offset;
        offset += sizes[i];
        visible[from..offset]
            .iter()
            .map(|&r| {
                let p = physical.iter().position(|c| c.rank == r).unwrap();
                physical.remove(p)
            })
            .collect::<Vec<_>>()
    });
    let [h0, h1, u] = [sizes[4], sizes[5], sizes[6]];
    permutation(&mut physical, 0, &mut |rest| {
        let unknown_hand = &rest[..u];
        if unknown_hand.windows(2).any(|p| p[0].deck_index() > p[1].deck_index()) {
            return;
        }
        let mut hand: Vec<_> = known.iter().chain(unknown_hand).copied().collect();
        let hidden = &rest[u..];
        assert_eq!(hidden.len(), h0 + h1);
        permutation(&mut hand, 0, &mut |opp| {
            let players = [
                Player { hand: own.clone(), open: open_own.clone(), hidden: hidden[..h0].to_vec() },
                Player { hand: opp.to_vec(), open: open_opp.clone(), hidden: hidden[h0..].to_vec() },
            ];
            let mut g = Game { discarded: discarded.clone(), ..Game::from_position(k.rules, DealSize::STANDARD, players, 0) };
            g.memory.picked_up(1, &known);
            g.record_public(PublicEvent::Cleared { seat: 0, reason: crate::bot::ClearReason::Ten, count: 1 });
            g.record_endgame_position();
            f(g);
        });
    });
}

fn play_out(mut g: Game, action: &Action) -> (u32, usize) {
    assert!(g.apply_action(action));
    let mut steps = 1;
    loop {
        if let Some(w) = g.winner {
            return (if w == 0 { 2 } else { 0 }, steps);
        }
        if g.is_draw() {
            return (1, steps);
        }
        let p = &g.players[g.turn];
        // Keep the Standard safety limit after checking winners and repetition draws.
        if g.rules == RuleSet::Standard && steps >= crate::rl::MAX_PLIES as usize {
            return (1, steps);
        }
        let prior: Option<Action> = None;
        #[cfg(feature = "observer-tables")]
        let prior = if g.rules == RuleSet::Standard { crate::standard_open::continuation(&g) } else { prior };
        let a = prior.or_else(|| continuation(&g.legal_actions(), &p.hand, &p.open)).expect("live menu has a policy action");
        assert!(g.apply_action(&a));
        steps += 1;
    }
}
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub keys: usize,
    pub worlds: usize,
    pub branches: usize,
    pub longest: usize,
    pub open: usize,
    pub hidden: usize,
    pub both: usize,
    pub values: [usize; 4],
    pub multiple_actions: usize,
}
impl Stats {
    pub fn fields(&self) -> [usize; 11] {
        [
            self.keys,
            self.worlds,
            self.branches,
            self.longest,
            self.open,
            self.hidden,
            self.both,
            self.values[0],
            self.values[1],
            self.values[2],
            self.values[3],
        ]
    }
    pub fn add_fields(&mut self, v: [usize; 11]) {
        self.keys += v[0];
        self.worlds += v[1];
        self.branches += v[2];
        self.longest = self.longest.max(v[3]);
        self.open += v[4];
        self.hidden += v[5];
        self.both += v[6];
        for i in 0..4 {
            self.values[i] += v[i + 7];
        }
    }
    pub fn boundary_fields(&self) -> [usize; 12] {
        let f = self.fields();
        std::array::from_fn(|i| if i == 11 { self.multiple_actions } else { f[i] })
    }
    pub fn add_boundary_fields(&mut self, v: [usize; 12]) {
        self.add_fields(v[..11].try_into().unwrap());
        self.multiple_actions += v[11];
    }
}
fn evaluate(k: ObsKey, stats: &mut Stats) -> (u16, u8) {
    let mut totals: Option<Vec<(u8, u32)>> = None;
    let mut count = 0u32;
    worlds(k, |g| {
        let p = &g.players[0];
        let mut ids: Vec<_> = g.legal_actions().into_iter().map(|a| (action_id(&a, &p.hand, &p.open).unwrap(), a)).collect();
        ids.sort_unstable_by_key(|(id, _)| *id);
        assert!(!ids.is_empty());
        let sums = totals.get_or_insert_with(|| ids.iter().map(|(id, _)| (*id, 0)).collect());
        assert_eq!(sums.len(), ids.len());
        for ((id, sum), (actual, a)) in sums.iter_mut().zip(ids.iter()) {
            assert_eq!(id, actual);
            let (points, len) = play_out(g.clone(), a);
            *sum += points;
            stats.branches += 1;
            stats.longest = stats.longest.max(len);
        }
        count += 1;
    });
    let actions = totals.unwrap();
    stats.multiple_actions += usize::from(actions.len() > 1);
    let (a, total) = actions.into_iter().max_by_key(|(id, v)| (*v, std::cmp::Reverse(*id))).unwrap();
    stats.worlds += count as usize;
    let value = ((total * u32::from(POINT) + count / 2) / count) as u16;
    stats.values[match value {
        0 => 0,
        POINT => 1,
        x if x == POINT * 2 => 2,
        _ => 3,
    }] += 1;
    (value, a)
}

pub fn rank_groups(rules: RuleSet, max: usize) -> Vec<u32> {
    fn visit(rules: RuleSet, min: usize, n: usize, cs: &mut Vec<Rank>, out: &mut Vec<u32>) {
        if cs.len() == n {
            if rules == RuleSet::Standard || cs.iter().any(|r| !matches!(r, Rank::Two | Rank::Ten | Rank::Ace)) {
                out.push(pack(cs.iter().copied()));
            }
            return;
        }
        for r in min..Rank::COUNT {
            let rank = Rank::ALL[r];
            if cs.iter().rev().take_while(|&&r| r == rank).count() == 4 {
                continue;
            }
            cs.push(rank);
            visit(rules, r, n, cs, out);
            cs.pop();
        }
    }
    assert!((2..=MAX_LIVE).contains(&max));
    let mut out = Vec::new();
    for n in 2..=max {
        visit(rules, 0, n, &mut Vec::new(), &mut out)
    }
    out.sort_unstable_by_key(|v| [(*v & 255) as u8, ((*v >> 8) & 255) as u8, ((*v >> 16) & 255) as u8]);
    out
}
fn group_keys(rules: RuleSet, live: u32, categories: &[usize]) -> BTreeSet<ObsKey> {
    let cards: Vec<_> = digits(live)
        .iter()
        .scan([0usize; Rank::COUNT], |n, r| {
            let c = Card::new(*r, Suit::ALL[n[r.index()]]);
            n[r.index()] += 1;
            Some(c)
        })
        .collect();
    let mut keys = BTreeSet::new();
    for mut cats in 0..categories.len().pow(cards.len() as u32) {
        let mut count = [0usize; 7];
        let mut hand = Vec::new();
        let mut known = Vec::new();
        let mut a = Vec::new();
        let mut b = Vec::new();
        for &c in &cards {
            let i = categories[cats % categories.len()];
            cats /= categories.len();
            count[i] += 1;
            match i {
                0 => hand.push(c),
                1 => known.push(c),
                2 => a.push(c),
                3 => b.push(c),
                _ => {}
            }
        }
        let [h, k, l, m, x, y, u] = count;
        if !valid_shape(h, k, l, m, x, y, u) {
            continue;
        }
        permutation(&mut a, 0, &mut |own| {
            permutation(&mut b, 0, &mut |opp| {
                keys.insert(key(rules, live, [&hand, &known, own, opp], [x, y], u));
            });
        });
    }
    keys
}
const ALL_CATEGORIES: &[usize] = &[0, 1, 2, 3, 4, 5, 6];
const CLOSED_CATEGORIES: &[usize] = &[0, 1, 4, 5, 6];

pub fn generate_rows(rules: RuleSet, groups: &[u32]) -> (Vec<u8>, Stats) {
    generate_filtered(rules, groups, ALL_CATEGORIES, |_| true)
}
pub fn generate_open_sample(rules: RuleSet, groups: &[u32], starting: usize) -> (Vec<u8>, Stats) {
    generate_layer(rules, groups, starting, true)
}

/// Generate an open-reserve layer or the union of closed positions
/// compatible with a starting size up to `starting`. The latter permits
/// the five partition categories with no public open reserve and gives
/// the identical canonical keys without enumerating irrelevant assignments.
pub fn generate_layer(rules: RuleSet, groups: &[u32], starting: usize, open: bool) -> (Vec<u8>, Stats) {
    let categories = if open { ALL_CATEGORIES } else { CLOSED_CATEGORIES };
    generate_filtered(rules, groups, categories, |k| {
        let s = k.sizes();
        (s[2] + s[3] > 0) == open && k.compatible_with(starting)
    })
}
fn generate_filtered(rules: RuleSet, groups: &[u32], categories: &[usize], include: impl Fn(ObsKey) -> bool) -> (Vec<u8>, Stats) {
    let mut bytes = Vec::new();
    let mut stats = Stats::default();
    for &live in groups {
        let mut keys: Vec<_> = group_keys(rules, live, categories).into_iter().filter(|&k| include(k)).collect();
        keys.sort_unstable_by(|a, b| a.compare(*b));
        for k in keys {
            let s = k.sizes();
            stats.keys += 1;
            let open = s[2] + s[3] > 0;
            let hidden = s[4] + s[5] > 0;
            stats.open += usize::from(open);
            stats.hidden += usize::from(hidden);
            stats.both += usize::from(open && hidden);
            let (v, a) = evaluate(k, &mut stats);
            bytes.extend(k.bytes);
            bytes.extend(v.to_le_bytes());
            bytes.push(a);
        }
    }
    (bytes, stats)
}
pub fn validate_rows(rules: RuleSet, body: &[u8]) -> Option<usize> {
    validate_shard_rows(rules, body, None)
}
pub fn validate_target_rows(rules: RuleSet, body: &[u8], groups: &[u32], live: usize, starting: usize) -> Option<usize> {
    validate_layer_rows(rules, body, groups, live, starting, true)
}

pub fn validate_layer_rows(rules: RuleSet, body: &[u8], groups: &[u32], live: usize, starting: usize, open: bool) -> Option<usize> {
    let rows = validate_shard_rows(rules, body, Some(groups))?;
    for row in body.as_chunks::<ROW_LEN>().0 {
        let key = ObsKey { rules, bytes: row[..KEY_LEN].try_into().ok()? };
        let s = key.sizes();
        if s.iter().sum::<usize>() != live || (s[2] + s[3] > 0) != open || !key.compatible_with(starting) {
            return None;
        }
    }
    Some(rows)
}
pub fn validate_shard_rows(rules: RuleSet, body: &[u8], groups: Option<&[u32]>) -> Option<usize> {
    if !body.len().is_multiple_of(ROW_LEN) {
        return None;
    }
    let mut prev: Option<ObsKey> = None;
    for row in body.as_chunks::<ROW_LEN>().0 {
        let k = ObsKey { rules, bytes: row[..KEY_LEN].try_into().ok()? };
        let value = u16::from_le_bytes(row[KEY_LEN..KEY_LEN + 2].try_into().ok()?);
        if !k.structurally_valid()
            || groups.is_some_and(|allowed| !allowed.contains(&k.live()))
            || value > POINT * 2
            || !matches!(row[KEY_LEN+2],1..=31|32..=36|PASS)
            || prev.is_some_and(|p| !p.compare(k).is_lt())
        {
            return None;
        }
        prev = Some(k);
    }
    Some(body.len() / ROW_LEN)
}
#[derive(Debug)]
pub struct Lookup {
    pub points: u16,
    pub action: Action,
}
pub struct Table {
    rules: RuleSet,
    bytes: Vec<u8>,
}
impl Table {
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        let rules = rules_of(bytes.get(..8)?)?;
        let rows = u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?) as usize;
        if validate_rows(rules, &bytes[12..])? != rows {
            return None;
        }
        Some(Self { rules, bytes })
    }
    pub fn lookup(&self, v: &Observation) -> Option<Lookup> {
        let k = ObsKey::from_observation(v).filter(|k| k.rules == self.rules)?;
        let rows = self.bytes.len().checked_sub(12)? / ROW_LEN;
        let (mut lo, mut hi) = (0, rows);
        while lo < hi {
            let m = (lo + hi) / 2;
            let at = 12 + m * ROW_LEN;
            let other = ObsKey { rules: self.rules, bytes: self.bytes[at..at + KEY_LEN].try_into().ok()? };
            match other.compare(k) {
                std::cmp::Ordering::Less => lo = m + 1,
                std::cmp::Ordering::Greater => hi = m,
                std::cmp::Ordering::Equal if other == k => {
                    let points = u16::from_le_bytes(self.bytes[at + KEY_LEN..at + KEY_LEN + 2].try_into().ok()?);
                    let action = v
                        .legal_actions
                        .iter()
                        .find(|a| action_id(a, &v.own_hand, &v.players[v.seat].open) == Some(self.bytes[at + KEY_LEN + 2]))?
                        .clone();
                    return Some(Lookup { points, action });
                }
                _ => return None,
            }
        }
        None
    }
}
pub fn evaluate_observation(v: &Observation) -> Option<Lookup> {
    let k = ObsKey::from_observation(v)?;
    let (points, id) = evaluate(k, &mut Stats::default());
    let action = v.legal_actions.iter().find(|a| action_id(a, &v.own_hand, &v.players[v.seat].open) == Some(id))?.clone();
    Some(Lookup { points, action })
}

#[cfg(test)]
pub(crate) mod tests {
    const HOUSE: RuleSet = RuleSet::House;
    const STANDARD: RuleSet = RuleSet::Standard;

    pub(crate) fn runtime_fixture(rules: RuleSet) -> (Observation, Vec<u8>) {
        let key = k(rules, &[3, 4, 8], &[], &[8], &[], &[], 2, 0, 0);
        let mut view = None;
        worlds(key, |game| view = Some(game.observation()));
        let mut bytes = magic(rules).to_vec();
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(key.bytes);
        bytes.extend(POINT.to_le_bytes());
        bytes.push(BLIND);
        (view.unwrap(), bytes)
    }

    use super::*;
    fn cs(rs: &[u8]) -> Vec<Card> {
        let mut n = [0usize; 15];
        rs.iter()
            .map(|&r| {
                let c = Card::try_from((r, n[r as usize] as u8)).unwrap();
                n[r as usize] += 1;
                c
            })
            .collect()
    }
    #[allow(clippy::too_many_arguments)]
    fn k(rules: RuleSet, l: &[u8], h: &[u8], kn: &[u8], a: &[u8], b: &[u8], x: usize, y: usize, u: usize) -> ObsKey {
        key(rules, pack(ranks(&cs(l), false)), [&cs(h), &cs(kn), &cs(a), &cs(b)], [x, y], u)
    }
    #[test]
    fn layout_constraints_capture_why_standard_house_sizes_have_no_open_rows_at_four_live() {
        assert!(!valid_shape(0, 0, 1, 1, 0, 0, 0));
        assert!(valid_shape(0, 0, 1, 0, 1, 1, 0)); // size 1
        assert!(valid_shape(0, 0, 1, 0, 2, 1, 0)); // size 2
        assert!(valid_shape(0, 1, 1, 0, 3, 0, 0)); // size 3 -> 5 live
        assert!(valid_shape(0, 1, 1, 0, 4, 0, 0)); // size 4 -> 6 live
        assert!(!valid_shape(0, 0, 1, 1, 3, 2, 0)); // no common size
    }
    #[test]
    fn ordered_open_actions_and_hidden_reveals_roundtrip_both_roles() {
        for (key, expected) in
            [(k(STANDARD, &[3, 4, 5, 8, 9], &[], &[], &[8], &[], 3, 1, 0), 24), (k(HOUSE, &[3, 4, 8, 9], &[], &[], &[8], &[3], 1, 1, 0), 2)]
        {
            let mut total = 0;
            worlds(key, |g| {
                for swap in [false, true] {
                    let mut g = g.clone();
                    if swap {
                        g.players.swap(0, 1);
                        g.turn = 1;
                        g.history.clear();
                        g.record_public(PublicEvent::Cleared { seat: 1, reason: crate::bot::ClearReason::Ten, count: 1 });
                    }
                    let v = g.observation();
                    assert_eq!(ObsKey::from_observation(&v), Some(key));
                    assert_eq!(v.phase, Phase::Play(Zone::Open));
                    let a = evaluate_observation(&v).unwrap();
                    assert!(matches!(a.action, Action::Play { from: VisibleZone::Open, .. }));
                    assert!(g.apply_action(&a.action));
                    assert!(g.players[usize::from(swap)].open.is_empty());
                }
                total += 1;
            });
            assert_eq!(total, expected);
        }
    }
    #[test]
    fn same_public_board_codec_keeps_open_order_and_does_not_peek_four_down() {
        for rules in [STANDARD, HOUSE] {
            let a = k(rules, &[3, 4, 5, 7, 8, 9], &[], &[9], &[3, 4], &[], 2, 1, 0);
            let b = k(rules, &[3, 4, 5, 7, 8, 9], &[], &[9], &[4, 3], &[], 2, 1, 0);
            assert_ne!(a, b);
        }
        let four = |rules| k(rules, &[2, 3, 4, 5, 8, 9], &[], &[8, 9], &[], &[], 4, 0, 0);
        worlds(four(STANDARD), |g| assert!(ObsKey::from_observation(&g.observation()).is_none()));
        let four = four(HOUSE);
        let mut total = 0;
        let (value, choice) = evaluate(four, &mut Stats::default());
        worlds(four, |g| {
            let v = g.observation();
            assert_eq!(ObsKey::from_observation(&v), Some(four));
            assert_eq!(v.phase, Phase::Play(Zone::Hidden));
            assert!(v.legal_actions.contains(&Action::RevealBlind { slot: 3 }));
            let got = evaluate_observation(&v).unwrap();
            assert_eq!(got.points, value);
            assert_eq!(action_id(&got.action, &[], &[]), Some(choice));
            total += 1;
        });
        assert_eq!(total, 48);
        let paired = k(HOUSE, &[2, 3, 4, 5, 8, 9], &[], &[9], &[8], &[], 4, 0, 0);
        worlds(paired, |g| {
            let v = g.observation();
            assert_eq!(ObsKey::from_observation(&v), Some(paired));
            assert_eq!(v.phase, Phase::Play(Zone::Open));
            assert!(matches!(evaluate_observation(&v).unwrap().action, Action::Play { from: VisibleZone::Open, .. }));
        });
    }
    #[test]
    fn actual_clear_then_public_eight_is_a_forced_win_by_the_fixed_continuation() {
        // Either hidden card (4 or 9) is ordinary. After a public eight
        // the other side's visible three cannot answer, so it picks up;
        // the initial side reveals its final ordinary card onto empty pile.
        for rules in [STANDARD, HOUSE] {
            let key = k(rules, &[3, 4, 8, 9], &[], &[], &[8], &[3], 1, 1, 0);
            worlds(key, |mut game| {
                let ten = Card::new(Rank::Ten, Suit::Spades);
                game.deal_size = DealSize::new(1).unwrap();
                game.history.clear();
                game.repetitions = Default::default();
                game.discarded.retain(|c| *c != ten);
                game.players[0].hand.push(ten);
                game.record_endgame_position();
                assert!(game.apply_action(&Action::Play { from: VisibleZone::Hand, slots: vec![0] }));
                let v = game.observation();
                if rules == STANDARD {
                    assert!(ObsKey::from_observation(&v).is_none());
                    return;
                }
                assert_eq!(ObsKey::from_observation(&v), Some(key));
                assert_eq!(evaluate_observation(&v).unwrap().points, POINT * 2);
                assert!(game.apply_action(&Action::Play { from: VisibleZone::Open, slots: vec![0] }));
                assert_eq!(game.legal_actions(), [Action::PickUp]);
                assert!(game.apply_action(&Action::PickUp));
                assert!(game.apply_action(&Action::RevealBlind { slot: 0 }));
                assert_eq!(game.winner, Some(0));
            });
        }
    }
    #[test]
    fn first_multiple_open_choices_for_start_three_are_at_six_live() {
        for rules in [STANDARD, HOUSE] {
            let root = k(rules, &[3, 4, 5, 7, 8, 9], &[], &[9], &[3, 4], &[], 3, 0, 0);
            let mut stats = Stats::default();
            let _ = evaluate(root, &mut stats);
            assert_eq!(stats.multiple_actions, 1);
            assert_eq!(stats.branches, 2 * stats.worlds);
            worlds(root, |g| assert_eq!(g.observation().legal_actions.len(), 2));
        }
    }
    #[test]
    fn exact_endpoints_and_fractional_hidden_outcomes() {
        let value = |key| evaluate(key, &mut Stats::default()).0;
        assert_eq!(value(k(HOUSE, &[3, 5], &[3], &[5], &[], &[], 0, 0, 0)), POINT * 2);
        // A last lone ace cannot win; passes to the opposing three.
        assert_eq!(value(k(HOUSE, &[3, 14], &[14], &[3], &[], &[], 0, 0, 0)), 0);
        // Sole hidden 3 wins, sole hidden ace loses; "1" need not mean
        // a certain draw. Genuine draw value, if reached, also scores one.
        assert_eq!(value(k(HOUSE, &[3, 14], &[], &[], &[], &[], 1, 1, 0)), POINT);
        let mixed = k(HOUSE, &[3, 4, 14], &[], &[], &[], &[], 1, 2, 0);
        let mut results = Vec::new();
        worlds(mixed, |g| results.push(play_out(g, &Action::RevealBlind { slot: 0 }).0));
        results.sort_unstable();
        assert_eq!(results, [0, 0, 2, 2, 2, 2]);
        assert_eq!(value(mixed), 43689); // 4/3, quantized at 1/32767.
    }
    #[test]
    fn every_placement_of_unseen_cards_is_counted_once() {
        // The two sevens are different physical cards. One was publicly
        // retained by seat 1, the other may appear in any anonymous slot.
        let pair = k(HOUSE, &[5, 7, 7, 8], &[], &[7], &[], &[], 2, 0, 1);
        let mut count = 0;
        let mut placements = BTreeSet::new();
        worlds(pair, |g| {
            count += 1;
            assert_eq!(ObsKey::from_observation(&g.observation()), Some(pair));
            placements.insert(g.players[0].hidden.iter().chain(&g.players[1].hand).map(|c| c.deck_index()).collect::<Vec<_>>());
        });
        assert_eq!(count, 12); // 3! anonymous placements × 2 opposing hand orders.
        assert_eq!(placements.len(), count);
        assert_ne!(pair, k(HOUSE, &[5, 7, 7, 8], &[], &[], &[], &[], 2, 0, 2));
    }
    #[test]
    fn suits_and_hand_order_change_neither_score_nor_cards_played() {
        let key = k(HOUSE, &[4, 4, 5, 14], &[4, 4, 14], &[5], &[], &[], 0, 0, 0);
        let mut real = None;
        worlds(key, |g| real = Some(g));
        let game = real.unwrap();
        let native = evaluate_observation(&game.observation()).unwrap();

        let mut renamed = game.clone();
        let remap = |c: &mut Card| *c = Card::new(c.rank, Suit::ALL[(c.suit.index() + c.rank.index() + 1) % 4]);
        renamed.players.iter_mut().flat_map(|p| &mut p.hand).for_each(remap);
        renamed.discarded.iter_mut().for_each(remap);
        renamed.memory = Default::default();
        renamed.memory.picked_up(1, &renamed.players[1].hand);
        renamed.repetitions = Default::default();
        renamed.record_endgame_position();
        let other = evaluate_observation(&renamed.observation()).unwrap();
        assert_eq!((other.points, &other.action), (native.points, &native.action));
        assert_eq!(play_out(renamed, &other.action), play_out(game.clone(), &native.action));

        let mut reordered = game.clone();
        reordered.players[0].hand.swap(1, 2);
        let other = evaluate_observation(&reordered.observation()).unwrap();
        let played = |g: &Game, a: &Action| {
            let Action::Play { from: VisibleZone::Hand, slots } = a else { panic!("expected a hand play") };
            slots.iter().map(|&i| g.players[0].hand[i].deck_index()).collect::<BTreeSet<_>>()
        };
        assert_eq!(played(&reordered, &other.action), played(&game, &native.action));
        assert_eq!(play_out(reordered, &other.action), play_out(game, &native.action));
    }
    #[test]
    fn the_score_never_uses_knowledge_of_the_hidden_cards() {
        // Find an information set for which seeing the hidden assignment
        // would change the best root move. Our score must not take this
        // illegal value-of-perfect-information shortcut.
        let fork = rank_groups(HOUSE, 4).into_iter().flat_map(|live| group_keys(HOUSE, live, CLOSED_CATEGORIES)).any(|key| {
            let (mut count, mut total) = (0u32, 0u32);
            worlds(key, |g| {
                count += 1;
                total += g.legal_actions().iter().map(|a| play_out(g.clone(), a).0).max().unwrap();
            });
            let informed = ((total * u32::from(POINT) + count / 2) / count) as u16;
            let honest = evaluate(key, &mut Stats::default()).0;
            assert!(informed >= honest);
            informed > honest
        });
        assert!(fork, "a hidden strategy fork exists");
    }
    #[test]
    fn every_two_card_position_in_a_real_deck_is_in_its_table() {
        for rules in [STANDARD, HOUSE] {
            // Four starting cards include every position of the smaller sizes.
            let start = if rules == HOUSE { 4 } else { 3 };
            let groups = rank_groups(rules, 2);
            let (body, stats) = generate_layer(rules, &groups, start, false);
            let mut bytes = magic(rules).to_vec();
            bytes.extend((stats.keys as u32).to_le_bytes());
            bytes.extend(body);
            let table = Table::open(bytes).unwrap();
            assert!(stats.keys > 100 && stats.hidden > 0);
            for key in groups.into_iter().flat_map(|live| group_keys(rules, live, CLOSED_CATEGORIES)) {
                worlds(key, |g| {
                    let v = g.observation();
                    assert_eq!(ObsKey::from_observation(&v), Some(key));
                    assert!(table.lookup(&v).is_some());
                });
            }
        }
    }
    #[test]
    fn actual_lookup_uses_equal_key_and_live_legal_action() {
        for (rules, other, k) in [
            (STANDARD, HOUSE, k(STANDARD, &[2, 14], &[14], &[2], &[], &[], 0, 0, 0)),
            (HOUSE, STANDARD, k(HOUSE, &[3, 4, 8, 9], &[], &[], &[8], &[3], 1, 1, 0)),
        ] {
            let (p, a) = evaluate(k, &mut Stats::default());
            let mut bytes = magic(rules).to_vec();
            bytes.extend(1u32.to_le_bytes());
            bytes.extend(k.bytes);
            bytes.extend(p.to_le_bytes());
            bytes.push(a);
            let table = Table::open(bytes).unwrap();
            // The same rows under the other rules are another table.
            worlds(ObsKey { rules: other, ..k }, |game| assert!(table.lookup(&game.observation()).is_none()));
            worlds(k, |mut game| {
                let got = table.lookup(&game.observation()).unwrap();
                assert_eq!(got.points, p);
                assert!(game.apply_action(&got.action));
                assert!(table.lookup(&game.observation()).is_none());
            });
        }
    }
}

#[path = "observation_open/packed.rs"]
pub mod packed;
