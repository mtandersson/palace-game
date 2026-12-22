//! Headless reinforcement-learning support: fixed-size feature encodings of
//! a seat's `Observation` and its legal actions, a privileged full-state
//! encoding for a training-only critic, and a batched self-play environment.
//!
//! The policy features read only `Observation`, the same information any
//! `Bot` receives. `privileged_state` reads the whole `Game` and must never
//! be used by a policy that plays; it exists for value targets in training.
use crate::bot::{Action, Bot, HeuristicBot, Observation, Phase, VisibleZone};
use crate::hard_bot::{two_seat_deal, two_seat_deal_with, EndgameTable, HardBot, RowChoice};
use crate::neural_bot::SetupNet;
use crate::{Card, DealSize, Game, Rank, Zone};
use std::sync::Arc;

const R: usize = Rank::COUNT;
/// Largest House deal the encodings are scaled for (blind slots, counts).
const MAX_ROW: usize = 8;

/// Policy observation width. See `encode_observation` for the layout.
pub const OBS_DIM: usize = 7 * R + (R + 1) + 4 + 7 + 3 + 2;
/// Per-action feature width. See `encode_action` for the layout.
pub const ACT_DIM: usize = 6 + R + R + 3 + MAX_ROW;
/// Privileged (training-only) state width.
pub const PRIV_DIM: usize = 7 * R + 2;

fn add_counts(out: &mut [f32], cards: &[Card]) {
    for c in cards {
        out[c.rank.index()] += 0.25;
    }
}

fn rank_counts(cards: &[Card]) -> [f32; R] {
    let mut out = [0.; R];
    add_counts(&mut out, cards);
    out
}

/// Ranks on top of the pile that a two does not reset: the effective top
/// rank (or none) and the length of the equal-rank run on top.
fn pile_top(pile: &[Card]) -> (Option<Rank>, usize) {
    let Some(top) = pile.last() else { return (None, 0) };
    let run = pile.iter().rev().take_while(|c| c.rank == top.rank).count();
    (Some(top.rank), run)
}

/// Layout (all values roughly in [0, 1]):
/// rank counts / 4 for own hand, own face-up, opponent face-up, pile,
/// cleared, known opponent hand, unknown cards (7 × 13); effective pile top
/// one-hot (13 ranks + empty); pile top run / 4, pile size / 52, stock / 52,
/// cleared / 52; own and opponent hand / 20, hidden / 8, face-up / 8, and
/// unknown opponent hand / 20 (7); zone one-hot (hand, open, hidden);
/// House flag and deal size / 8.
pub fn encode_observation(view: &Observation, out: &mut [f32]) {
    assert_eq!(out.len(), OBS_DIM);
    out.fill(0.);
    let me = view.seat;
    let opp = 1 - me;
    let k = &view.card_knowledge;
    let groups: [&[Card]; 7] =
        [&view.own_hand, &view.players[me].open, &view.players[opp].open, &view.pile, &k.cleared, &k.known_opponent_hand, &k.unknown];
    for (i, cards) in groups.into_iter().enumerate() {
        add_counts(&mut out[i * R..(i + 1) * R], cards);
    }
    let mut o = 7 * R;
    let (top, run) = pile_top(&view.pile);
    out[o + top.map_or(R, Rank::index)] = 1.;
    o += R + 1;
    out[o] = run as f32 / 4.;
    out[o + 1] = view.pile.len() as f32 / 52.;
    out[o + 2] = view.stock_count as f32 / 52.;
    out[o + 3] = view.discarded_count as f32 / 52.;
    o += 4;
    let (mine, theirs) = (&view.players[me], &view.players[opp]);
    out[o] = mine.hand_count as f32 / 20.;
    out[o + 1] = mine.hidden_count as f32 / MAX_ROW as f32;
    out[o + 2] = mine.open.len() as f32 / MAX_ROW as f32;
    out[o + 3] = theirs.hand_count as f32 / 20.;
    out[o + 4] = theirs.hidden_count as f32 / MAX_ROW as f32;
    out[o + 5] = theirs.open.len() as f32 / MAX_ROW as f32;
    out[o + 6] = k.unknown_opponent_hand as f32 / 20.;
    o += 7;
    if let Phase::Play(zone) = view.phase {
        out[o + match zone {
            Zone::Hand => 0,
            Zone::Open => 1,
            Zone::Hidden => 2,
        }] = 1.;
    }
    o += 3;
    out[o] = f32::from(u8::from(view.rules == crate::RuleSet::House));
    out[o + 1] = (mine.open.len() + mine.hidden_count).max(1) as f32 / (2 * MAX_ROW) as f32;
    debug_assert_eq!(o + 2, OBS_DIM);
}

/// Layout: kind one-hot (hand play, face-up play, blind, gamble, pick up,
/// pass); rank counts / 4 of the cards played; one-hot rank that ends on
/// top; number of cards / 4, straight flag, empties-the-zone flag; blind
/// slot one-hot. Actions are described by what they do, never by suits, so
/// suit-equivalent menu entries share features (and therefore scores).
pub fn encode_action(view: &Observation, action: &Action, out: &mut [f32]) {
    assert_eq!(out.len(), ACT_DIM);
    out.fill(0.);
    let kind = match action {
        Action::Play { from: VisibleZone::Hand, .. } => 0,
        Action::Play { from: VisibleZone::Open, .. } => 1,
        Action::RevealBlind { .. } => 2,
        Action::Gamble => 3,
        Action::PickUp => 4,
        Action::Pass => 5,
    };
    out[kind] = 1.;
    match action {
        Action::Play { from, slots } => {
            let zone = match from {
                VisibleZone::Hand => &view.own_hand,
                VisibleZone::Open => &view.players[view.seat].open,
            };
            let cards: Vec<Card> = slots.iter().filter_map(|&i| zone.get(i).copied()).collect();
            let counts = rank_counts(&cards);
            out[6..6 + R].copy_from_slice(&counts);
            let straight = cards.windows(2).any(|w| w[0].rank != w[1].rank);
            // A straight puts its highest rank on top; a group is one rank.
            if let Some(top) = cards.iter().map(|c| c.rank).max() {
                out[6 + R + top.index()] = 1.;
            }
            let o = 6 + 2 * R;
            out[o] = cards.len() as f32 / 4.;
            out[o + 1] = f32::from(u8::from(straight));
            out[o + 2] = f32::from(u8::from(cards.len() == zone.len()));
        }
        Action::RevealBlind { slot } => out[6 + 2 * R + 3 + (*slot).min(MAX_ROW - 1)] = 1.,
        _ => {}
    }
}

/// Training-only full state from `seat`'s perspective: rank counts / 4 of
/// own hand, own hidden row, opponent hand, opponent hidden row, stock (as a
/// set), own face-up and opponent face-up; then whose turn it is and the
/// stock size / 52.
pub fn privileged_state(game: &Game, seat: usize, out: &mut [f32]) {
    assert_eq!(out.len(), PRIV_DIM);
    out.fill(0.);
    let (me, opp) = (&game.players[seat], &game.players[1 - seat]);
    let groups: [&[Card]; 7] = [&me.hand, &me.hidden, &opp.hand, &opp.hidden, &game.stock, &me.open, &opp.open];
    for (i, cards) in groups.into_iter().enumerate() {
        add_counts(&mut out[i * R..(i + 1) * R], cards);
    }
    out[7 * R] = f32::from(u8::from(game.turn == seat));
    out[7 * R + 1] = game.stock.len() as f32 / 52.;
}

/// Who plays the seat the learner does not control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Opponent {
    /// The learner chooses for both seats.
    SelfPlay,
    Random,
    Heuristic,
    Medium,
    Hard,
    /// Hard with the endgame table (`PALACE_TABLEBASE` or the default path).
    HardTable,
}

impl Opponent {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "self" => Self::SelfPlay,
            "random" => Self::Random,
            "heuristic" | "easy" => Self::Heuristic,
            "medium" => Self::Medium,
            "hard" => Self::Hard,
            "hard-table" => Self::HardTable,
            _ => return None,
        })
    }

    fn bot(self, seat: usize, seed: u64) -> Option<Box<dyn Bot + Send>> {
        match self {
            Self::SelfPlay => None,
            Self::Random => Some(Box::new(RandomBot(seed | 1))),
            Self::Heuristic => Some(Box::new(HeuristicBot::new(seed))),
            Self::Medium => Some(Box::new(HardBot::medium_for_seat(seat))),
            Self::Hard => Some(Box::new(HardBot::hard_for_seat(seat))),
            Self::HardTable => {
                Some(Box::new(HardBot::hard_with_tablebase_for_seat(seat).expect("hard-table needs the packed endgame table")))
            }
        }
    }
}

/// Uniform over the legal menu. A baseline and a smoke-test opponent.
pub struct RandomBot(pub u64);

impl Bot for RandomBot {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if view.legal_actions.is_empty() {
            return None;
        }
        // xorshift64; the state is never zero.
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Some(view.legal_actions[(self.0 % view.legal_actions.len() as u64) as usize].clone())
    }
}

/// Plies after which a game is adjudicated a draw. The rules already end
/// repetitive endgames; this only guards training against pathological loops.
pub const MAX_PLIES: u32 = 1000;

/// Result of one environment slot's step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepResult {
    /// The game ended during this step (including opponent replies).
    pub done: bool,
    /// Winning seat, or `None` for a draw. Only meaningful when `done`.
    pub winner: Option<usize>,
    /// The game hit `MAX_PLIES` rather than a rule ending.
    pub truncated: bool,
    /// Seat the learner played in the finished game (before any reset).
    pub learner_seat: usize,
    /// The game was cut off at a position the endgame table covers (see
    /// `VecEnv::set_table_cutoff`). `winner` is then `None`; the result is
    /// `cut_value` for `cut_seat` and `-cut_value` for the other seat.
    pub cut: bool,
    pub cut_seat: usize,
    pub cut_value: f32,
}

/// One running game and its fixed opponent.
/// Setup features: rank counts / 4 of the seat's whole pool (hand and open
/// after stacking) and of the chosen face-up row, deal size / 8 and extra
/// pool cards / 8. Only the seat's own cards: hidden cards stay unknown.
pub const SETUP_DIM: usize = 2 * R + 2;

pub fn encode_setup(hand: &[Card], open: &[Card], row: &[Card], n: usize, out: &mut [f32]) {
    assert_eq!(out.len(), SETUP_DIM);
    out.fill(0.);
    let pool: Vec<Card> = hand.iter().chain(open).copied().collect();
    add_counts(&mut out[..R], &pool);
    add_counts(&mut out[R..2 * R], row);
    out[2 * R] = n as f32 / 8.;
    out[2 * R + 1] = pool.len().saturating_sub(2 * n) as f32 / 8.;
}

/// Every face-up row of `n` cards from the pool, one per rank multiset.
pub fn setup_candidates(hand: &[Card], open: &[Card], n: usize) -> Vec<Vec<Card>> {
    let mut pool: Vec<Card> = hand.iter().chain(open).copied().collect();
    pool.sort_by_key(|c| (u8::from(c.rank), c.deck_index()));
    let mut out: Vec<Vec<Card>> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    fn visit(pool: &[Card], n: usize, prefix: &mut Vec<Card>, f: &mut impl FnMut(&[Card])) {
        if prefix.len() == n {
            f(prefix);
            return;
        }
        for i in 0..pool.len() {
            if pool.len() - i < n - prefix.len() {
                break;
            }
            prefix.push(pool[i]);
            visit(&pool[i + 1..], n, prefix, f);
            prefix.pop();
        }
    }
    visit(&pool, n, &mut Vec::with_capacity(n), &mut |row| {
        let ranks: Vec<u8> = row.iter().map(|c| u8::from(c.rank)).collect();
        if seen.insert(ranks) {
            out.push(row.to_vec());
        }
    });
    out
}

/// How the `home` seat chooses its face-up row (the other seat: deep).
#[derive(Clone, Default)]
pub enum SetupMode {
    /// The deep plan's own row, as in Medium and Hard.
    #[default]
    Deep,
    /// A uniformly random candidate row (exploration for training data).
    Random,
    /// The candidate with the highest learned value.
    Net(Arc<SetupNet>),
    /// The network's row, or with probability `explore` a random one
    /// (training data concentrated near good rows).
    Explore(Arc<SetupNet>, f32),
}

impl SetupMode {
    fn choose(&self, hand: &[Card], open: &[Card], deep: Vec<Card>, n: usize, rng: u64) -> Vec<Card> {
        match self {
            Self::Deep => deep,
            Self::Random => {
                let mut c = setup_candidates(hand, open, n);
                let i = (splitmix(rng) % c.len() as u64) as usize;
                c.swap_remove(i)
            }
            Self::Explore(net, p) => {
                let roll = (splitmix(rng ^ 0xe5) >> 40) as f32 / (1u64 << 24) as f32;
                if roll < *p {
                    Self::Random.choose(hand, open, deep, n, rng)
                } else {
                    Self::Net(net.clone()).choose(hand, open, deep, n, rng)
                }
            }
            Self::Net(net) => {
                let mut x = [0f32; SETUP_DIM];
                setup_candidates(hand, open, n)
                    .into_iter()
                    .map(|row| {
                        encode_setup(hand, open, &row, n, &mut x);
                        (net.value(&x), row)
                    })
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, row)| row)
                    .unwrap_or(deep)
            }
        }
    }
}

/// The candidate row with the highest learned value (deep's row if none).
pub fn best_row(net: &SetupNet, hand: &[Card], open: &[Card], deep: Vec<Card>, n: usize) -> Vec<Card> {
    SetupMode::Net(Arc::new(net.clone())).choose(hand, open, deep, n, 0)
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub fn standard_deal(seed: u64) -> Game {
    let mut game = Game::with_observed_setup(seed, crate::RuleSet::Standard, DealSize::STANDARD);
    game.auto_draw_setup();
    game.start();
    game
}

pub struct EnvSlot {
    standard: bool,
    pub game: Game,
    /// Seat the learner controls. Under self-play, whoever is to move.
    learner: usize,
    opponent: Option<Box<dyn Bot + Send>>,
    kind: Opponent,
    size: DealSize,
    next_seed: u64,
    seed_stride: u64,
    plies: u32,
    view: Observation,
    /// Deal each seed twice (`seed / 2`), the learner taking seat `seed % 2`.
    duplicate: bool,
    /// The learner's assigned seat for this game (`seed % 2`). Under
    /// self-play the caller can use it to seat two different policies.
    home: usize,
    /// End games where the endgame table takes over (training only).
    cutoff: Option<Arc<EndgameTable>>,
    /// How the `home` seat picks its face-up row, and the other seat.
    setup: SetupMode,
    other_setup: SetupMode,
    /// The `home` seat's setup features in the current game, and in the
    /// game that finished at the last step.
    setup_feat: [f32; SETUP_DIM],
    last_setup: [f32; SETUP_DIM],
}

impl EnvSlot {
    fn new(kind: Opponent, size: DealSize, seed: u64, seed_stride: u64, duplicate: bool, standard: bool) -> Self {
        let game = if standard { standard_deal(seed) } else { two_seat_deal(seed, size).unwrap() };
        let view = game.observation();
        let mut slot = Self {
            standard,
            game,
            learner: 0,
            opponent: None,
            kind,
            size,
            next_seed: seed,
            seed_stride,
            plies: 0,
            view,
            duplicate,
            home: 0,
            cutoff: None,
            setup: SetupMode::Deep,
            other_setup: SetupMode::Deep,
            setup_feat: [0.; SETUP_DIM],
            last_setup: [0.; SETUP_DIM],
        };
        slot.reset();
        slot
    }

    /// Deal the next seed. Seats alternate by seed so the learner plays both
    /// sides of the opening rule equally often.
    fn reset(&mut self) {
        let seed = self.next_seed;
        self.next_seed = self.next_seed.wrapping_add(self.seed_stride);
        let deal = if self.duplicate { seed >> 1 } else { seed };
        self.learner = (seed & 1) as usize;
        self.home = self.learner;
        let (n, home, mode, rng) = (self.size.get(), self.home, self.setup.clone(), seed ^ 0x5e70_95e7);
        let mut feat = [0f32; SETUP_DIM];
        let other = self.other_setup.clone();
        let mut keep_deep = |hand: &[Card], open: &[Card], deep: Vec<Card>| other.choose(hand, open, deep, n, rng ^ 0x0de1);
        let mut mine = |hand: &[Card], open: &[Card], deep: Vec<Card>| {
            let row = mode.choose(hand, open, deep, n, rng);
            encode_setup(hand, open, &row, n, &mut feat);
            row
        };
        let picks: [RowChoice<'_>; 2] = if home == 0 { [&mut mine, &mut keep_deep] } else { [&mut keep_deep, &mut mine] };
        self.game = if self.standard { standard_deal(deal) } else { two_seat_deal_with(deal, self.size, picks).unwrap() };
        self.setup_feat = feat;
        self.opponent = self.kind.bot(1 - self.learner, deal ^ 0xa5a5_5a5a);
        self.plies = 0;
        self.advance();
    }

    /// Let the opponent move until it is the learner's turn or the game ends.
    /// Returns a finished game's result without resetting.
    fn advance(&mut self) -> Option<StepResult> {
        loop {
            if let Some(result) = self.finished() {
                return Some(result);
            }
            if let Some(result) = self.table_cut() {
                return Some(result);
            }
            if self.kind == Opponent::SelfPlay {
                self.learner = self.game.turn;
            }
            if self.game.turn == self.learner {
                self.view = self.game.observation();
                return None;
            }
            let bot = self.opponent.as_mut().expect("non-self-play has an opponent");
            self.game.bot_turn_with(bot.as_mut()).expect("built-in opponents play legal moves");
            self.plies += 1;
        }
    }

    /// The table only covers an empty stock and a just-cleared pile.
    fn table_cut(&self) -> Option<StepResult> {
        let table = self.cutoff.as_ref()?;
        if !self.game.stock.is_empty() || !self.game.pile.is_empty() {
            return None;
        }
        let view = self.game.observation();
        let (_, value) = table.lookup(&view)?;
        Some(StepResult {
            done: true,
            winner: None,
            truncated: false,
            learner_seat: self.learner,
            cut: true,
            cut_seat: view.seat,
            cut_value: value,
        })
    }

    fn finished(&self) -> Option<StepResult> {
        let truncated = self.plies >= MAX_PLIES;
        (self.game.is_finished() || truncated).then_some(StepResult {
            done: true,
            winner: self.game.winner,
            truncated: truncated && !self.game.is_finished(),
            learner_seat: self.learner,
            ..Default::default()
        })
    }

    /// The learner's current view (always a live decision).
    pub fn view(&self) -> &Observation {
        &self.view
    }

    pub fn learner(&self) -> usize {
        self.learner
    }

    /// The learner's assigned seat in the current game (see `home`).
    pub fn home(&self) -> usize {
        self.home
    }

    /// Apply the learner's choice (an index into `view().legal_actions`),
    /// run the opponent, and auto-reset a finished game.
    pub fn step(&mut self, choice: usize) -> StepResult {
        let action = self.view.legal_actions.get(choice).cloned().expect("choice indexes the legal menu");
        let acted = self.learner;
        assert!(self.game.apply_action(&action), "menu action was legal");
        self.plies += 1;
        match self.advance() {
            Some(mut result) => {
                result.learner_seat = acted;
                self.last_setup = self.setup_feat;
                self.reset();
                result
            }
            None => StepResult { learner_seat: acted, ..Default::default() },
        }
    }
}

/// A batch of independent games stepped in parallel on OS threads.
///
/// Usage: read `observe` (policy features in CSR form: action rows for env
/// `i` are `offsets[i]..offsets[i + 1]`), choose one index per env, `step`.
pub struct VecEnv {
    pub slots: Vec<EnvSlot>,
    threads: usize,
    table: Option<Arc<EndgameTable>>,
    standard_table: Option<crate::hard_bot::StandardTable>,
}

/// Flat buffers for one batch of decisions.
#[derive(Default)]
pub struct Batch {
    /// `n × OBS_DIM`
    pub obs: Vec<f32>,
    /// `n × PRIV_DIM`, from the learner's seat.
    pub privileged: Vec<f32>,
    /// `total_actions × ACT_DIM`
    pub actions: Vec<f32>,
    /// `n + 1` row offsets into `actions`.
    pub offsets: Vec<usize>,
    /// `n` seats to move.
    pub seats: Vec<usize>,
    /// `n` assigned learner seats (`EnvSlot::home`); empty outside `VecEnv`.
    pub homes: Vec<usize>,
    /// With an endgame table: the table's move as a menu index, or -1.
    pub table_choice: Vec<i64>,
    /// With an endgame table: the expected result for the seat to move in
    /// [-1, 1], or NaN where the table does not cover the position.
    pub table_value: Vec<f32>,
}

impl Batch {
    pub fn new() -> Self {
        Self { offsets: vec![0], ..Default::default() }
    }

    /// Number of decisions.
    pub fn len(&self) -> usize {
        self.seats.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }

    /// Append one decision: `view` must be `game.observation()`.
    pub fn push(&mut self, game: &Game, view: &Observation) {
        let at = self.obs.len();
        self.obs.resize(at + OBS_DIM, 0.);
        encode_observation(view, &mut self.obs[at..]);
        let at = self.privileged.len();
        self.privileged.resize(at + PRIV_DIM, 0.);
        privileged_state(game, view.seat, &mut self.privileged[at..]);
        for action in &view.legal_actions {
            let at = self.actions.len();
            self.actions.resize(at + ACT_DIM, 0.);
            encode_action(view, action, &mut self.actions[at..]);
        }
        self.offsets.push(self.offsets.last().copied().unwrap_or(0) + view.legal_actions.len());
        self.seats.push(view.seat);
    }

    /// Concatenate `other` after `self`.
    pub fn extend(&mut self, other: Batch) {
        let base = *self.offsets.last().unwrap_or(&0);
        self.obs.extend(other.obs);
        self.privileged.extend(other.privileged);
        self.actions.extend(other.actions);
        self.offsets.extend(other.offsets.into_iter().skip(1).map(|o| o + base));
        self.seats.extend(other.seats);
    }
}

/// Decisions recorded from games between two expert bots.
#[derive(Default)]
pub struct ExpertData {
    pub batch: Batch,
    /// The expert's choice, as an index into each decision's menu. When the
    /// expert proposes a suit-equivalent of a menu entry, the first entry
    /// with the same features is used.
    pub labels: Vec<usize>,
    /// Final result from the deciding seat's view: 1 win, -1 loss, 0 draw.
    pub outcome: Vec<f32>,
    pub games: usize,
}

/// Play `games` seeded games between two `expert` bots and record every
/// decision with the expert's choice. With probability `explore` a uniformly
/// random legal action is played instead (still labelled with the expert's
/// choice) so the data covers positions the expert would not reach.
pub fn collect_expert(expert: Opponent, size: DealSize, games: usize, seed: u64, explore: f64, threads: usize) -> ExpertData {
    assert!(expert != Opponent::SelfPlay, "an expert must be a built-in bot");
    let threads = threads.max(1);
    let per = games.div_ceil(threads);
    let parts: Vec<ExpertData> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    let mut data = ExpertData { batch: Batch::new(), ..Default::default() };
                    let mut rng = RandomBot(seed ^ 0x9e37_79b9_7f4a_7c15 ^ (t as u64 + 1).wrapping_mul(0xbf58_476d_1ce4_e5b9) | 1);
                    let mut feats = vec![0.; ACT_DIM];
                    for g in (t * per)..((t + 1) * per).min(games) {
                        let deal = seed.wrapping_add(g as u64);
                        let mut game = two_seat_deal(deal, size).expect("expert data needs House with 3 or 4 per row");
                        let mut bots = [expert.bot(0, deal).unwrap(), expert.bot(1, deal ^ 0x55).unwrap()];
                        let first = data.labels.len();
                        let mut plies = 0;
                        while !game.is_finished() && plies < MAX_PLIES {
                            let view = game.observation();
                            let proposed = bots[view.seat].choose(&view).expect("expert decides");
                            let label = view.legal_actions.iter().position(|a| *a == proposed).unwrap_or_else(|| {
                                let mut target = vec![0.; ACT_DIM];
                                encode_action(&view, &proposed, &mut target);
                                view.legal_actions
                                    .iter()
                                    .position(|a| {
                                        encode_action(&view, a, &mut feats);
                                        feats == target
                                    })
                                    .expect("expert move has a menu equivalent")
                            });
                            data.batch.push(&game, &view);
                            data.labels.push(label);
                            rng.0 ^= rng.0 << 13;
                            rng.0 ^= rng.0 >> 7;
                            rng.0 ^= rng.0 << 17;
                            let played =
                                if ((rng.0 >> 11) as f64 / (1u64 << 53) as f64) < explore { rng.choose(&view).unwrap() } else { proposed };
                            assert!(game.apply_action(&played), "legal");
                            plies += 1;
                        }
                        let winner = if game.is_finished() { game.winner } else { None };
                        for &seat in &data.batch.seats[first..] {
                            data.outcome.push(match winner {
                                Some(w) if w == seat => 1.,
                                Some(_) => -1.,
                                None => 0.,
                            });
                        }
                        data.games += 1;
                    }
                    data
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all = ExpertData { batch: Batch::new(), ..Default::default() };
    for part in parts {
        all.batch.extend(part.batch);
        all.labels.extend(part.labels);
        all.outcome.extend(part.outcome);
        all.games += part.games;
    }
    all
}

impl VecEnv {
    /// `n` games starting at `seed`, `seed + 1`, …; each slot then strides by
    /// `n`, so every seed is dealt at most once across the batch.
    pub fn new(n: usize, kind: Opponent, size: DealSize, seed: u64, threads: usize) -> Self {
        Self::with_duplicate(n, kind, size, seed, threads, false)
    }

    /// As `new`; with `duplicate`, consecutive seeds `2k` and `2k + 1` deal
    /// the same cards with the learner in opposite seats, for evaluation.
    pub fn with_duplicate(n: usize, kind: Opponent, size: DealSize, seed: u64, threads: usize, duplicate: bool) -> Self {
        Self::with_rules(n, kind, size, seed, threads, duplicate, crate::RuleSet::House)
    }

    pub fn with_rules(n: usize, kind: Opponent, size: DealSize, seed: u64, threads: usize, duplicate: bool, rules: crate::RuleSet) -> Self {
        let standard = rules == crate::RuleSet::Standard;
        assert!(!standard || (size == DealSize::STANDARD && matches!(kind, Opponent::SelfPlay | Opponent::Random | Opponent::Heuristic)));
        let slots = (0..n).map(|i| EnvSlot::new(kind, size, seed.wrapping_add(i as u64), n as u64, duplicate, standard)).collect();
        Self { slots, threads: threads.max(1), table: None, standard_table: None }
    }

    /// End each game at the first position the endgame table covers, with
    /// the table's value as the result (training only). Takes effect from
    /// the next decision. Returns false if the table cannot be opened.
    pub fn set_table_cutoff(&mut self, on: bool) -> bool {
        if on && self.slots.first().is_some_and(|s| s.standard) {
            return false;
        }
        let table = if on {
            match self.table.clone().or_else(|| EndgameTable::open().map(Arc::new)) {
                Some(t) => Some(t),
                None => return false,
            }
        } else {
            None
        };
        for slot in &mut self.slots {
            slot.cutoff = table.clone();
        }
        true
    }

    /// Consult the endgame table in `observe` (see `Batch::table_choice`).
    /// Returns false if the table cannot be opened.
    pub fn use_tablebase(&mut self) -> bool {
        if self.slots.first().is_some_and(|s| s.standard) {
            self.standard_table = crate::hard_bot::StandardTable::open();
            return self.standard_table.is_some();
        }
        self.table = EndgameTable::open().map(Arc::new);
        self.table.is_some()
    }

    /// Set how each game's `home` seat chooses its face-up row, and
    /// re-deal every slot so all games from here on use it.
    pub fn set_setup(&mut self, mode: SetupMode) {
        let other = self.slots.first().map(|s| s.other_setup.clone()).unwrap_or_default();
        self.set_setups(mode, other);
    }

    /// As `set_setup`, also setting how the other seat picks its row.
    pub fn set_setups(&mut self, mode: SetupMode, other: SetupMode) {
        for slot in &mut self.slots {
            slot.setup = mode.clone();
            slot.other_setup = other.clone();
            slot.reset();
        }
    }

    /// Setup features of the `home` seat in each slot's last finished game
    /// (valid where the last step reported `done`), `len() * SETUP_DIM`.
    pub fn setup_records(&self) -> Vec<f32> {
        self.slots.iter().flat_map(|s| s.last_setup).collect()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn observe(&self) -> Batch {
        let mut b = Batch::new();
        for slot in &self.slots {
            let view = slot.view();
            b.push(&slot.game, view);
            b.homes.push(slot.home());
            if self.table.is_some() || self.standard_table.is_some() {
                let hit = match &self.standard_table {
                    Some(table) => table.lookup(view),
                    None => self.table.as_ref().and_then(|table| table.lookup(view)),
                };
                let choice =
                    hit.as_ref().and_then(|(action, _)| action.as_ref()).and_then(|a| view.legal_actions.iter().position(|x| x == a));
                b.table_choice.push(choice.map_or(-1, |i| i as i64));
                b.table_value.push(hit.map_or(f32::NAN, |(_, v)| v));
            }
        }
        b
    }

    /// Step every env with its chosen menu index, in parallel.
    pub fn step(&mut self, choices: &[usize]) -> Vec<StepResult> {
        assert_eq!(choices.len(), self.slots.len());
        let mut results = vec![StepResult::default(); self.slots.len()];
        let chunk = self.slots.len().div_ceil(self.threads).max(1);
        std::thread::scope(|scope| {
            for ((slots, picks), out) in self.slots.chunks_mut(chunk).zip(choices.chunks(chunk)).zip(results.chunks_mut(chunk)) {
                scope.spawn(move || {
                    for ((slot, &pick), r) in slots.iter_mut().zip(picks).zip(out) {
                        *r = slot.step(pick);
                    }
                });
            }
        });
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size() -> DealSize {
        DealSize::new(3).unwrap()
    }

    #[test]
    fn encodings_have_declared_widths_and_finite_values() {
        let mut env = VecEnv::new(8, Opponent::Heuristic, size(), 11, 2);
        for _ in 0..400 {
            let b = env.observe();
            assert_eq!(b.obs.len(), 8 * OBS_DIM);
            assert_eq!(b.actions.len(), b.offsets[8] * ACT_DIM);
            assert!(b.obs.iter().chain(&b.actions).chain(&b.privileged).all(|x| x.is_finite()));
            for i in 0..8 {
                assert!(b.offsets[i + 1] > b.offsets[i], "every decision has a move");
            }
            let picks: Vec<usize> = (0..8).map(|i| (b.offsets[i + 1] - b.offsets[i]) - 1).collect();
            env.step(&picks);
        }
    }

    #[test]
    fn policy_features_ignore_concealed_cards() {
        // Swap two cards between the opponent's hand and the stock: nothing
        // public changes, so the learner's features must not change either.
        for seed in 0..64 {
            let mut game = two_seat_deal(seed, size()).unwrap();
            let me = game.turn;
            let opp = 1 - me;
            let view = game.observation();
            let mut before = vec![0.; OBS_DIM];
            encode_observation(&view, &mut before);
            let unknown_in_hand = game.players[opp].hand.iter().position(|c| !view.card_knowledge.known_opponent_hand.contains(c));
            let (Some(h), false) = (unknown_in_hand, game.stock.is_empty()) else { continue };
            let s = game.stock.len() - 1;
            std::mem::swap(&mut game.players[opp].hand[h], &mut game.stock[s]);
            let mut after = vec![0.; OBS_DIM];
            encode_observation(&game.observation(), &mut after);
            assert_eq!(before, after, "seed {seed}");
        }
    }

    #[test]
    fn expert_data_is_aligned_and_labels_are_legal() {
        let d = collect_expert(Opponent::Heuristic, size(), 24, 5, 0.1, 3);
        assert_eq!(d.games, 24);
        let n = d.batch.len();
        assert!(n > 24 * 10);
        assert_eq!((d.labels.len(), d.outcome.len(), d.batch.offsets.len()), (n, n, n + 1));
        assert_eq!(d.batch.obs.len(), n * OBS_DIM);
        assert_eq!(d.batch.actions.len(), d.batch.offsets[n] * ACT_DIM);
        for i in 0..n {
            assert!(d.labels[i] < d.batch.offsets[i + 1] - d.batch.offsets[i]);
        }
        assert!(d.outcome.iter().any(|&o| o > 0.) && d.outcome.iter().any(|&o| o < 0.));
    }

    #[test]
    fn safety_limit_only_truncates_unfinished_games() {
        let mut slot = EnvSlot::new(Opponent::SelfPlay, DealSize::STANDARD, 42, 1, false, true);
        slot.plies = MAX_PLIES;
        assert!(slot.finished().unwrap().truncated);
        slot.game.winner = Some(1);
        let result = slot.finished().unwrap();
        assert_eq!(result.winner, Some(1));
        assert!(!result.truncated);
    }

    #[test]
    fn standard_env_matches_desktop() {
        let mut env = VecEnv::with_rules(2, Opponent::SelfPlay, DealSize::STANDARD, 42, 1, true, crate::RuleSet::Standard);
        let mut game = Game::with_observed_setup(21, crate::RuleSet::Standard, DealSize::new(4).unwrap());
        game.auto_draw_setup();
        game.start();
        for (seat, slot) in env.slots.iter().enumerate() {
            assert_eq!(slot.home(), seat);
            assert_eq!(slot.view(), &game.observation());
        }
        assert!(env.table.is_none());
        assert!(!env.set_table_cutoff(true));
    }

    #[test]
    fn duplicate_env_deals_each_seed_to_both_seats() {
        let env = VecEnv::with_duplicate(2, Opponent::Heuristic, size(), 10, 1, true);
        let (a, b) = (&env.slots[0], &env.slots[1]);
        assert_ne!(a.learner(), b.learner());
        assert_ne!(a.home(), b.home());
        assert_eq!(a.game.players[0].hidden, b.game.players[0].hidden);
    }

    #[test]
    fn selfplay_games_finish_and_seats_alternate() {
        let mut env = VecEnv::new(4, Opponent::SelfPlay, size(), 3, 1);
        let mut finished = 0;
        let mut rng = RandomBot(99);
        while finished < 40 {
            let picks: Vec<usize> = env
                .slots
                .iter()
                .map(|s| {
                    let a = rng.choose(s.view()).unwrap();
                    s.view().legal_actions.iter().position(|x| *x == a).unwrap()
                })
                .collect();
            finished += env.step(&picks).iter().filter(|r| r.done).count();
        }
    }
}

#[cfg(test)]
mod setup_tests {
    use super::*;

    #[test]
    fn deep_mode_deals_exactly_the_old_games() {
        let size = DealSize::new(3).unwrap();
        for seed in 0..64 {
            let old = two_seat_deal(seed, size).unwrap();
            let mut a = |_: &[Card], _: &[Card], row: Vec<Card>| row;
            let mut b = |_: &[Card], _: &[Card], row: Vec<Card>| row;
            let new = two_seat_deal_with(seed, size, [&mut a, &mut b]).unwrap();
            for s in 0..2 {
                assert_eq!(old.players[s].open, new.players[s].open);
                assert_eq!(old.players[s].hand, new.players[s].hand);
                assert_eq!(old.players[s].hidden, new.players[s].hidden);
            }
            assert_eq!(old.stock, new.stock);
        }
    }

    #[test]
    fn candidates_are_distinct_rows_from_the_pool() {
        let size = DealSize::new(3).unwrap();
        for seed in 0..64 {
            let mut seen = None;
            let mut pick = |hand: &[Card], open: &[Card], row: Vec<Card>| {
                let c = setup_candidates(hand, open, 3);
                let ranks = |r: &[Card]| {
                    let mut v: Vec<u8> = r.iter().map(|c| u8::from(c.rank)).collect();
                    v.sort();
                    v
                };
                assert!(c.iter().any(|x| ranks(x) == ranks(&row)), "deep's row is a candidate");
                let set: std::collections::HashSet<_> = c.iter().map(|x| ranks(x)).collect();
                assert_eq!(set.len(), c.len());
                seen = Some(c.len());
                c.last().unwrap().clone()
            };
            let mut keep = |_: &[Card], _: &[Card], row: Vec<Card>| row;
            let g = two_seat_deal_with(seed, size, [&mut pick, &mut keep]).unwrap();
            assert!(seen.unwrap() >= 1 && g.players[0].open.len() == 3);
        }
    }

    #[test]
    fn random_setup_games_finish_and_record_features() {
        let mut env = VecEnv::new(16, Opponent::SelfPlay, DealSize::new(3).unwrap(), 9, 2);
        env.set_setup(SetupMode::Random);
        let mut done = 0;
        for _ in 0..20_000 {
            let picks = vec![0; env.len()];
            for (i, r) in env.step(&picks).iter().enumerate() {
                if r.done {
                    done += 1;
                    let f = &env.setup_records()[i * SETUP_DIM..(i + 1) * SETUP_DIM];
                    let row: f32 = f[R..2 * R].iter().sum::<f32>() * 4.;
                    assert!((row - 3.).abs() < 1e-4, "a recorded row has 3 cards");
                }
            }
            if done > 50 {
                break;
            }
        }
        assert!(done > 50);
    }
}

#[cfg(test)]
mod table_diagnostics {
    use super::*;
    use crate::bot::PublicEvent;

    /// Run with: cargo test --no-default-features --lib table_coverage -- --ignored --nocapture
    #[test]
    #[ignore]
    fn table_coverage() {
        let table = EndgameTable::open().expect("set PALACE_TABLEBASE");
        let (mut late, mut just_cleared, mut keyed, mut hits) = (0, 0, 0, 0);
        let mut last_events = std::collections::HashMap::new();
        for seed in 0..3000u64 {
            let mut g = two_seat_deal(seed, DealSize::new(3).unwrap()).unwrap();
            let mut bots = [HardBot::medium_for_seat(0), HardBot::medium_for_seat(1)];
            while !g.is_finished() {
                let v = g.observation();
                if v.stock_count == 0 && v.pile.is_empty() && v.discarded_count >= 46 {
                    late += 1;
                    let kind = match v.history.last() {
                        Some(PublicEvent::Cleared { seat, .. }) if *seat == v.seat => "cleared by mover",
                        Some(PublicEvent::Cleared { .. }) => "cleared by other",
                        Some(PublicEvent::PickedUp { .. }) => "picked up",
                        Some(PublicEvent::Played { .. }) => "played",
                        Some(PublicEvent::Revealed { .. }) => "revealed",
                        Some(PublicEvent::Passed { .. }) => "passed",
                        None => "none",
                    };
                    *last_events.entry(kind).or_insert(0) += 1;
                    if kind == "cleared by mover" {
                        just_cleared += 1;
                    }
                    if crate::observation_open::ObsKey::from_observation(&v).is_some() {
                        keyed += 1;
                    }
                    if table.lookup(&v).is_some() {
                        hits += 1;
                    }
                }
                g.bot_turn_with(&mut bots[v.seat]).unwrap();
            }
        }
        println!("late {late} just_cleared {just_cleared} keyed {keyed} hits {hits} last events {last_events:?}");
    }
}
