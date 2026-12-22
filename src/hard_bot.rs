//! House opponents with L13 setup and observation-only move selection.
#[cfg(test)]
mod archive_fixture;
#[cfg(feature = "table-downloads")]
pub mod download;
pub(crate) mod search;
mod search_memory;
mod standard;
pub use standard::{StandardBot, StandardTable};
pub(crate) mod setup;

use crate::bot::house_ladder::CapacityGuard;
use crate::bot::{Action, Bot, Observation};
use crate::observation_open::{packed::PackedFile, ObsKey, POINT};
use crate::{Card, DealSize, Game, RuleSet};

/// The only supported size presets are the two replayed and qualified ones.
pub fn hard_available(rules: RuleSet, size: DealSize) -> bool {
    rules == RuleSet::House && matches!(size.get(), 3 | 4)
}

/// Per-match House policy. A bot can see only its own observation.
pub struct HardBot {
    policy: PlayPolicy,
    tablebase: Option<PackedFile>,
}

enum PlayPolicy {
    Archived(CapacityGuard),
    Searched(search::Search),
    Neural(crate::neural_bot::NeuralBot),
}

// Identical to the qualified stage-four experiment's seed for the desktop seat.
const SEARCH_SEED: u64 = 0xf932_61a0_71a9_f4eb;

const DEFAULT_TABLEBASE: &str = "target/palace-tablebase/palace-through-six-with-actions.packed";

fn tablebase_path() -> std::path::PathBuf {
    std::env::var_os("PALACE_TABLEBASE").unwrap_or_else(|| DEFAULT_TABLEBASE.into()).into()
}

fn open_tablebase() -> Option<PackedFile> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let path = tablebase_path();
    let table = PackedFile::open(&path);
    if table.is_some() {
        eprintln!("House bot opened packed tablebase at {}", path.display());
    } else {
        eprintln!("House bot could not open packed tablebase at {}", path.display());
    }
    table
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardSetupChange {
    Swap { at: usize },
    Stack { inserted: usize },
    Return { from: usize, count: usize },
    Sort,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HardSetupState {
    /// Fully public faces, in table order. An extra is stacked after its base.
    pub open: Vec<Card>,
    pub extra: Vec<bool>,
    /// Faces that were publicly returned and are still held, in canonical
    /// order, never in the opponent's actual hand order.
    pub known_hand: Vec<Card>,
    pub hand_count: usize,
    pub stock_count: usize,
}

impl HardSetupState {
    fn observe_mapped(game: &Game) -> Self {
        let open = &game.players[0].open;
        Self {
            open: open.clone(),
            extra: (0..open.len()).map(|slot| game.is_setup_extra(slot)).collect(),
            known_hand: game.card_knowledge(1).unwrap().known_opponent_hand,
            hand_count: game.players[0].hand.len(),
            stock_count: game.stock.len(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HardSetupStep {
    pub change: HardSetupChange,
    pub after: HardSetupState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HardSetupTrace {
    pub initial: HardSetupState,
    pub steps: Vec<HardSetupStep>,
}

impl HardSetupTrace {
    pub fn final_state(&self) -> &HardSetupState {
        self.steps.last().map_or(&self.initial, |step| &step.after)
    }
}

impl HardBot {
    /// Create a fresh deal with the actual archived bot setup. The human
    /// still controls their unarranged row; all draws are executed by rules.
    /// The trace exposes just the public exchanges and counts, not private draws.
    /// The formerly Hard desktop policy, now selected as Medium.
    pub fn deal(seed: u64, size: DealSize) -> Option<(Game, Self, HardSetupTrace)> {
        if !hard_available(RuleSet::House, size) {
            return None;
        }
        Some(Self::deal_with_tablebase(seed, size, open_tablebase()))
    }

    /// The qualified stage-four policy uses the same setup and optional table.
    pub fn deal_search(seed: u64, size: DealSize) -> Option<(Game, Self, HardSetupTrace)> {
        if !hard_available(RuleSet::House, size) {
            return None;
        }
        Some(Self::deal_with_policy(seed, size, open_tablebase(), Self::search_policy()))
    }

    /// The reinforcement-learned policy (built in, or `PALACE_NEURAL`) with
    /// Hard's "deep" setup and the optional endgame table. A learned face-up
    /// row is used only when `PALACE_NEURAL_SETUP` names a setup network.
    pub fn deal_neural(seed: u64, size: DealSize) -> Option<(Game, Self, HardSetupTrace)> {
        if !hard_available(RuleSet::House, size) {
            return None;
        }
        let net = crate::neural_bot::NeuralBot::open(seed)?;
        // Deep's face-up row unless a setup network was asked for: the learned
        // row only helped against the network itself, not Medium or Hard.
        let setup = crate::neural_bot::setup_path().and_then(|p| crate::neural_bot::SetupNet::load(&p));
        let n = size.get();
        let mut pick = |hand: &[Card], open: &[Card], deep: Vec<Card>| match &setup {
            Some(s) => crate::rl::best_row(s, hand, open, deep, n),
            None => deep,
        };
        Some(Self::deal_with_policy_row(seed, size, open_tablebase(), PlayPolicy::Neural(net), &mut pick))
    }

    fn search_policy() -> PlayPolicy {
        PlayPolicy::Searched(search::Search::new(setup::policy("deep", 1), SEARCH_SEED))
    }

    fn deal_with_tablebase(seed: u64, size: DealSize, tablebase: Option<PackedFile>) -> (Game, Self, HardSetupTrace) {
        Self::deal_with_policy(seed, size, tablebase, PlayPolicy::Archived(setup::policy("deep", 1)))
    }

    fn deal_with_policy(seed: u64, size: DealSize, tablebase: Option<PackedFile>, policy: PlayPolicy) -> (Game, Self, HardSetupTrace) {
        Self::deal_with_policy_row(seed, size, tablebase, policy, &mut |_, _, row| row)
    }

    fn deal_with_policy_row(
        seed: u64,
        size: DealSize,
        tablebase: Option<PackedFile>,
        policy: PlayPolicy,
        pick: RowChoice<'_>,
    ) -> (Game, Self, HardSetupTrace) {
        let mut game = Game::raw_deal(seed, RuleSet::House, size);
        game.players.swap(0, 1);
        let mut trace = HardSetupTrace { initial: HardSetupState::observe_mapped(&game), steps: Vec::new() };
        let n = size.get();
        setup::arrange_seat_with(
            &mut game,
            setup::Plan::from_name("deep", n),
            n,
            |g, change| {
                trace.steps.push(HardSetupStep { change, after: HardSetupState::observe_mapped(g) });
            },
            pick,
        );
        game.players.swap(0, 1);
        game.setup_stacked = false;
        // Restore seat-based public knowledge after running the legal setup
        // operations in their existing, seat-zero setup interface.
        game.memory = Default::default();
        game.memory.picked_up(1, &trace.final_state().known_hand);
        (game, Self { policy, tablebase }, trace)
    }
}

fn lookup(local: Option<&mut PackedFile>, view: &Observation, key: ObsKey) -> Option<crate::observation_open::packed::Recommendation> {
    if let Some(table) = local {
        return table.lookup(view, key);
    }
    #[cfg(feature = "table-downloads")]
    if let Some(table) = download::TABLE.get() {
        return table.try_lock().ok()?.lookup(view, key);
    }
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        crate::observation_open::packed::browser::lookup(view, key)
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    None
}

impl HardBot {
    /// Medium (archived policy) for either seat, without the endgame table.
    /// For headless self-play and evaluation; pair with `two_seat_deal`.
    pub fn medium_for_seat(seat: usize) -> Self {
        Self { policy: PlayPolicy::Archived(setup::policy("deep", seat)), tablebase: None }
    }

    /// Hard (searched policy) for either seat, without the endgame table.
    pub fn hard_for_seat(seat: usize) -> Self {
        let policy = PlayPolicy::Searched(search::Search::new(
            setup::policy("deep", seat),
            if seat == 1 { SEARCH_SEED } else { SEARCH_SEED ^ 0x5eed },
        ));
        Self { policy, tablebase: None }
    }

    /// Hard at full strength: as `hard_for_seat`, plus the packed endgame
    /// table from `PALACE_TABLEBASE` or the default path, as in the desktop
    /// app. `None` if the table cannot be opened.
    /// Requires the `zstd` feature: without it the packed table opens but
    /// no block can be decompressed, so every lookup would silently miss.
    pub fn hard_with_tablebase_for_seat(seat: usize) -> Option<Self> {
        if !cfg!(feature = "zstd") {
            return None;
        }
        let tablebase = Some(PackedFile::open(&tablebase_path())?);
        Some(Self { tablebase, ..Self::hard_for_seat(seat) })
    }

    /// Whether the endgame table used by Hard can be opened.
    pub fn tablebase_available() -> bool {
        cfg!(feature = "zstd") && PackedFile::open(&tablebase_path()).is_some()
    }
}

/// A started House game where *both* seats used the archived "deep" opening
/// arrangement through the ordinary legal setup operations, so self-play and
/// evaluation are symmetric between seats. `None` outside 3 or 4 per row.
pub fn two_seat_deal(seed: u64, size: DealSize) -> Option<Game> {
    if !hard_available(RuleSet::House, size) {
        return None;
    }
    Some(setup::fixture(seed, size.get() as u8, ["deep", "deep"]).0)
}

pub use setup::RowChoice;

/// As `two_seat_deal`, with each seat's final face-up row chosen by `pick`
/// (given hand, open cards after stacking, and the deep plan's own row).
pub fn two_seat_deal_with(seed: u64, size: DealSize, pick: [RowChoice<'_>; 2]) -> Option<Game> {
    if !hard_available(RuleSet::House, size) {
        return None;
    }
    Some(setup::fixture_with(seed, size.get() as u8, ["deep", "deep"], pick).0)
}

impl Bot for HardBot {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if let Some(key) = ObsKey::from_observation(view) {
            if let Some(hit) = lookup(self.tablebase.as_mut(), view, key).and_then(|hit| hit.action) {
                eprintln!("House bot used tablebase move {hit:?}");
                return Some(hit);
            }
        }
        match &mut self.policy {
            PlayPolicy::Archived(bot) => bot.choose(view),
            PlayPolicy::Searched(bot) => bot.choose(view),
            PlayPolicy::Neural(bot) => bot.choose(view),
        }
    }
}

/// Shared, thread-safe access to Hard's packed endgame table for other
/// policies (for example a learned bot). The table is built from public
/// information under the observer model, the same knowledge Hard uses.
pub struct EndgameTable(std::sync::Mutex<PackedFile>);

impl EndgameTable {
    /// Open the table from `PALACE_TABLEBASE` or the default path. `None`
    /// without the `zstd` feature, which every lookup needs.
    pub fn open() -> Option<Self> {
        if !cfg!(feature = "zstd") {
            return None;
        }
        PackedFile::open(&tablebase_path()).map(|file| Self(std::sync::Mutex::new(file)))
    }

    /// For a covered position: the recommended action (if any) and the
    /// expected result for the acting seat in [-1, 1] (draw counts as 0).
    pub fn lookup(&self, view: &Observation) -> Option<(Option<Action>, f32)> {
        let key = ObsKey::from_observation(view)?;
        let hit = self.0.lock().ok()?.lookup(view, key)?;
        Some((hit.action, f32::from(hit.points) / f32::from(POINT) - 1.0))
    }
}

/// Caches the tablebase estimate for the current public position.
#[derive(Default)]
pub struct EndgameScore {
    standard: standard::Score,
    tablebase: std::cell::OnceCell<Option<PackedFile>>,
    last: Option<(ObsKey, Option<u16>)>,
}

impl EndgameScore {
    pub fn display_points(stored_points: u16) -> f32 {
        f32::from(stored_points) / f32::from(POINT)
    }

    /// Returns the stored point value in units of POINT per point.
    /// Uses the table's modeled continuation from the acting seat.
    pub fn points(&mut self, view: &Observation) -> Option<u16> {
        if view.rules == RuleSet::Standard {
            return self.standard.points(view);
        }
        let key = ObsKey::from_observation(view)?;
        if cfg!(target_arch = "wasm32") {
            return lookup(None, view, key).map(|r| r.points);
        }
        if let Some((previous, points)) = self.last {
            if previous == key {
                return points;
            }
        }
        self.tablebase.get_or_init(|| PackedFile::open(&tablebase_path()));
        let local = self.tablebase.get_mut().and_then(Option::as_mut);
        // A missing table can become available during this same turn.
        #[cfg(feature = "table-downloads")]
        if local.is_none() && download::TABLE.get().is_none() {
            return None;
        }
        let points = lookup(local, view, key).map(|hit| hit.points);
        self.last = Some((key, points));
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_uses_the_file_move_and_falls_back_on_a_miss() {
        let (view, mut bytes) = crate::observation_open::tests::runtime_fixture();
        let size = DealSize::STANDARD;
        let (_, mut baseline, _) = HardBot::deal_with_tablebase(1, size, None);
        let fallback = baseline.choose(&view).unwrap();
        let action = view.legal_actions.iter().find(|action| **action != fallback).unwrap();
        let Action::RevealBlind { slot } = *action else { panic!("expected blind reveal") };
        *bytes.last_mut().unwrap() = 32 | slot as u8;

        let path = std::env::temp_dir().join(format!("palace-tablebase-test-{}", std::process::id()));
        use crate::observation_open::packed::{pack, Codec, Mode};
        let codec = if cfg!(feature = "zstd") { Codec::Zstd } else { Codec::Plain };
        let (packed, _) = pack(&bytes, Mode::Recommend, codec, 1024).unwrap();
        std::fs::write(&path, packed).unwrap();
        let mut score = EndgameScore { standard: Default::default(), tablebase: PackedFile::open(&path).into(), last: None };
        assert_eq!(score.points(&view), Some(POINT));
        let mut outside_table = view.clone();
        outside_table.history.clear();
        assert_eq!(score.points(&outside_table), None);
        drop(score);
        let tablebase = PackedFile::open(&path).unwrap();
        let (_, mut bot, _) = HardBot::deal_with_tablebase(1, size, Some(tablebase));
        assert_eq!(bot.choose(&view).as_ref(), Some(action));
        let mut outside_table = view;
        outside_table.history.clear();
        let (_, mut baseline, _) = HardBot::deal_with_tablebase(1, size, None);
        assert_eq!(bot.choose(&outside_table), baseline.choose(&outside_table));
        drop(bot);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn searched_and_archived_share_only_the_setup_and_optional_table() {
        for n in [3, 4] {
            let size = DealSize::new(n).unwrap();
            let (mut game, mut hard, trace) = HardBot::deal_with_policy(211, size, None, HardBot::search_policy());
            let (medium, _, medium_trace) = HardBot::deal_with_tablebase(211, size, None);
            assert_eq!(trace, medium_trace);
            assert_eq!(game.observation(), medium.observation());
            assert!(matches!(hard.policy, PlayPolicy::Searched(_)));
            game.start();
            for _ in 0..512 {
                if game.is_finished() {
                    break;
                }
                let legal = game.legal_actions();
                let action = if game.turn == 1 { game.bot_turn_with(&mut hard) } else { game.try_bot_turn() }.unwrap();
                assert!(legal.contains(&action));
            }
            assert!(game.is_finished(), "seeded {n}-card smoke game should finish");
        }
    }

    #[test]
    fn exact_archived_policy_and_seat1_setup_when_human_seat_is_prepared_first() {
        for n in [3, 4] {
            let size = DealSize::new(n).unwrap();
            for seed in 0..96 {
                let (mut current, mut bot, trace) = HardBot::deal_with_tablebase(seed, size, None);
                // Independent baseline above is the archived two-seat fixture.
                // Its seat 0 setup here never consumes stock; seat 1 therefore
                // gets the same raw deck and archive-consistent policy seed.
                let (mut reference, draws) = setup::fixture(seed, n, ["l10", "deep"]);
                assert_eq!(trace.initial.stock_count - trace.final_state().stock_count, draws[1]);
                assert_eq!(current.players[1].hand, reference.players[1].hand);
                assert_eq!(current.players[1].open, reference.players[1].open);
                assert_eq!(current.players[1].hidden, reference.players[1].hidden);
                assert_eq!(current.stock, reference.stock);
                assert_eq!(
                    current.card_knowledge(0).unwrap().known_opponent_hand,
                    reference.card_knowledge(0).unwrap().known_opponent_hand
                );

                // Recreate the reference's independently arranged human row, to
                // compare full legal decisions (including known-card history).
                current.players[0] = reference.players[0].clone();
                current.memory = reference.memory.clone();
                current.start();
                let mut reference_bot = setup::policy("deep", 1);
                for _ in 0..24 {
                    if current.is_finished() {
                        break;
                    }
                    assert_eq!(current.observation(), reference.observation());
                    let (a, b) = if current.turn == 1 {
                        (current.bot_turn_with(&mut bot), reference.bot_turn_with(&mut reference_bot))
                    } else {
                        (current.try_bot_turn(), reference.try_bot_turn())
                    };
                    assert_eq!(a.unwrap(), b.unwrap());
                }
            }
        }
    }

    #[test]
    fn recorded_faces_and_counts_are_public_during_hard_setup() {
        let mut draws_seen = [false; 2];
        for (i, n) in [3, 4].into_iter().enumerate() {
            for seed in 0..160 {
                let (g, _, trace) = HardBot::deal_with_tablebase(seed, DealSize::new(n).unwrap(), None);
                assert!(g.setup && g.setup_extras.is_empty());
                let mut old = &trace.initial;
                assert_eq!(old.hand_count, n as usize);
                assert!(old.known_hand.is_empty());
                for step in &trace.steps {
                    let next = &step.after;
                    match step.change {
                        HardSetupChange::Swap { at } => {
                            assert_eq!((next.hand_count, next.stock_count), (old.hand_count, old.stock_count));
                            assert!(next.known_hand.contains(&old.open[at]));
                        }
                        HardSetupChange::Stack { inserted } => {
                            draws_seen[i] = true;
                            assert_eq!((next.hand_count, next.stock_count + 1), (old.hand_count, old.stock_count));
                            assert!(next.extra[inserted]);
                            assert_eq!(next.open[inserted].rank, next.open[inserted - 1].rank);
                            assert!(next.known_hand.iter().all(|c| old.known_hand.contains(c)));
                        }
                        HardSetupChange::Return { from, count } => {
                            assert_eq!((next.hand_count, next.stock_count), (old.hand_count + count, old.stock_count));
                            assert!(old.open[from..from + count].iter().all(|c| next.known_hand.contains(c)));
                        }
                        HardSetupChange::Sort => {
                            assert_eq!((next.hand_count, next.stock_count), (old.hand_count, old.stock_count));
                            assert_eq!(next.known_hand, old.known_hand);
                        }
                    }
                    assert!(next.known_hand.iter().all(|c| !next.open.contains(c)));
                    old = next;
                }
                assert_eq!(old.open, g.players[1].open);
                assert_eq!(old.known_hand, g.card_knowledge(0).unwrap().known_opponent_hand);
            }
        }
        assert_eq!(draws_seen, [true; 2]);
        for n in [1, 2, 5, 6, 7, 8] {
            assert!(HardBot::deal(1, DealSize::new(n).unwrap()).is_none());
        }
    }
}

#[cfg(all(test, feature = "observer-tables"))]
mod observation_coverage;

#[cfg(all(test, feature = "observer-tables"))]
mod observation_coverage5;
