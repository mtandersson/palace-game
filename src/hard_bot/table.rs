//! Endgame table access under either rule set: a packed file on disk, the
//! desktop download, or the copy a browser holds.
use crate::bot::{Action, Bot, Observation};
use crate::observation_open::{
    packed::{PackedFile, Recommendation},
    ObsKey, POINT,
};
use crate::RuleSet;
use std::cell::OnceCell;
use std::path::PathBuf;

/// The environment variable naming a local file, and where it is otherwise.
pub(super) const fn location(rules: RuleSet) -> (&'static str, &'static str) {
    match rules {
        RuleSet::House => ("PALACE_TABLEBASE", "target/palace-tablebase/palace-through-six-with-actions.packed"),
        RuleSet::Standard => ("PALACE_STANDARD_TABLEBASE", "target/palace-tablebase/standard/standard-through-six.packed"),
    }
}

fn path(rules: RuleSet) -> PathBuf {
    let (env, default) = location(rules);
    std::env::var_os(env).unwrap_or_else(|| default.into()).into()
}

/// The local file for a bot, if there is one.
pub(super) fn open_local(rules: RuleSet, bot: &str) -> Option<PackedFile> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let path = path(rules);
    let table = PackedFile::open(&path, rules);
    if table.is_some() {
        eprintln!("{bot} opened packed tablebase at {}", path.display());
    } else if path.exists() || std::env::var_os(location(rules).0).is_some() {
        eprintln!("{bot} could not open packed tablebase at {}", path.display());
    }
    table
}

pub(super) fn lookup(local: Option<&mut PackedFile>, view: &Observation, key: ObsKey) -> Option<Recommendation> {
    if let Some(table) = local {
        return table.lookup(view, key);
    }
    #[cfg(feature = "table-downloads")]
    if let Some(table) = super::download::table(view.rules).get() {
        return table.try_lock().ok()?.lookup(view, key);
    }
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        crate::observation_open::packed::browser::lookup(view, key)
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    None
}

/// Plays the table's move where the table covers the position, and any
/// other policy's move elsewhere. Sees only its own observation.
pub struct TableBot {
    pub(super) name: &'static str,
    pub(super) policy: Box<dyn Bot + Send>,
    pub(super) local: Option<PackedFile>,
}

impl TableBot {
    pub(super) fn new(name: &'static str, policy: impl Bot + Send + 'static, local: Option<PackedFile>) -> Self {
        Self { name, policy: Box::new(policy), local }
    }
}

impl Bot for TableBot {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if let Some(key) = ObsKey::from_observation(view) {
            if let Some(hit) = lookup(self.local.as_mut(), view, key).and_then(|hit| hit.action) {
                eprintln!("{} used tablebase move {hit:?}", self.name);
                return Some(hit);
            }
        }
        self.policy.choose(view)
    }
}

/// Shared, thread-safe access to a packed endgame table for other policies
/// (for example a learned bot). The tables are built from public information
/// under the observer model, the same knowledge the bots use. Headless runs
/// need a local file and never download one.
pub struct EndgameTable(std::sync::Mutex<PackedFile>);

impl EndgameTable {
    /// Open the table from its environment variable or the default path.
    /// `None` without the `zstd` feature, which every lookup needs.
    pub fn open(rules: RuleSet) -> Option<Self> {
        if !cfg!(feature = "zstd") {
            return None;
        }
        PackedFile::open(&path(rules), rules).map(|file| Self(std::sync::Mutex::new(file)))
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
    /// One local file per rule set, opened on first use.
    local: [OnceCell<Option<PackedFile>>; 2],
    last: Option<(ObsKey, Option<u16>)>,
}

impl EndgameScore {
    pub fn display_points(stored_points: u16) -> f32 {
        f32::from(stored_points) / f32::from(POINT)
    }

    /// Returns the stored point value in units of POINT per point.
    /// Uses the table's modeled continuation from the acting seat.
    pub fn points(&mut self, view: &Observation) -> Option<u16> {
        let key = ObsKey::from_observation(view)?;
        if cfg!(target_arch = "wasm32") {
            return lookup(None, view, key).map(|r| r.points);
        }
        if let Some((previous, points)) = self.last {
            if previous == key {
                return points;
            }
        }
        let local = &mut self.local[view.rules as usize];
        local.get_or_init(|| PackedFile::open(&path(view.rules), view.rules));
        let local = local.get_mut().and_then(Option::as_mut);
        // A missing table can become available during this same turn.
        #[cfg(feature = "table-downloads")]
        if local.is_none() && super::download::table(view.rules).get().is_none() {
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
    use crate::bot::StandardMedium;
    use crate::neural_bot::NeuralBot;
    use crate::observation_open::{packed, tests::runtime_fixture};
    use crate::HeuristicBot;

    #[test]
    fn move_and_score_come_from_the_table_for_the_rules_in_play() {
        let codec = if cfg!(feature = "zstd") { packed::Codec::Zstd } else { packed::Codec::Plain };
        let files = [RuleSet::Standard, RuleSet::House].map(|rules| {
            let (view, mut raw) = runtime_fixture(rules);
            let fallback = HeuristicBot::new(1).choose(&view).unwrap();
            let action = view.legal_actions.iter().find(|action| **action != fallback).unwrap().clone();
            let Action::RevealBlind { slot } = action else { panic!("expected blind reveal") };
            *raw.last_mut().unwrap() = 32 | slot as u8;
            let (bytes, _) = packed::pack(&raw, packed::Mode::Recommend, codec, 1024).unwrap();
            let path = std::env::temp_dir().join(format!("palace-table-test-{rules:?}-{}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            (rules, path, view, action, fallback)
        });
        let open = |i: usize| PackedFile::open(&files[i].1, files[i].0);
        let mut score = EndgameScore { local: [open(0).into(), open(1).into()], last: None };
        for (i, (rules, path, view, action, fallback)) in files.iter().enumerate() {
            let other = &files[1 - i];
            assert!(PackedFile::open(path, other.0).is_none(), "a {rules:?} file is not a {:?} table", other.0);
            assert_eq!(score.points(view), Some(POINT));
            let mut bot = TableBot::new("Test", HeuristicBot::new(1), open(i));
            assert_eq!(bot.choose(view).as_ref(), Some(action));
            // The other rule set's table never answers.
            bot.local = open(1 - i);
            assert_eq!(bot.choose(view).as_ref(), Some(fallback));
            bot.local = open(i);
            let mut outside = view.clone();
            outside.history.clear();
            assert_eq!(score.points(&outside), None);
            assert_eq!(bot.choose(&outside).as_ref(), Some(fallback));
        }
        drop(score);
        for (_, path, ..) in files {
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn a_miss_is_remembered_under_both_rule_sets() {
        for rules in [RuleSet::Standard, RuleSet::House] {
            let (view, mut raw) = runtime_fixture(rules);
            let key = ObsKey::from_observation(&view).unwrap();
            // A table which covers only another position.
            assert_eq!(raw[12], 0x43, "live ranks start with three and four");
            raw[12] = 0x53;
            let (bytes, _) = packed::pack(&raw, packed::Mode::Recommend, packed::Codec::Plain, 1024).unwrap();
            let path = std::env::temp_dir().join(format!("palace-miss-test-{rules:?}-{}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            let mut score = EndgameScore::default();
            score.local[rules as usize] = PackedFile::open(&path, rules).into();
            assert_eq!(score.points(&view), None);
            assert_eq!(score.last, Some((key, None)));
            drop(score);
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    #[ignore = "requires the complete Standard table"]
    fn real_standard_move_overrides_network() {
        verify_override(TableBot::standard_neural(42).expect("Standard model"), || NeuralBot::standard(42).unwrap());
    }

    #[test]
    #[ignore = "requires the complete Standard table"]
    fn real_standard_move_overrides_medium() {
        verify_override(TableBot::standard_medium(42), || StandardMedium::new(42));
    }

    fn verify_override<B: Bot>(mut bot: TableBot, baseline: impl Fn() -> B) {
        let mut score = EndgameScore::default();
        for seed in 0..5000 {
            let mut game = crate::rl::standard_deal(seed);
            for _ in 0..crate::rl::MAX_PLIES {
                if game.is_finished() {
                    break;
                }
                if game.turn == 1 && game.discarded_count() >= 46 && game.pile.is_empty() {
                    let view = game.observation();
                    if let Some(key) = ObsKey::from_observation(&view) {
                        let hit = bot.local.as_mut().expect("local table").lookup(&view, key).expect("covered");
                        let mut baseline = baseline();
                        let normal = baseline.choose(&view);
                        if hit.action.is_some() && hit.action != normal && matches!(normal, Some(Action::Play { .. })) {
                            assert_eq!(score.points(&view), Some(hit.points));
                            assert_eq!(bot.choose(&view), hit.action);
                            eprintln!("Seed {seed}, fallback {normal:?}, points {}", hit.points);
                            game.bot_turn_with(&mut bot).unwrap();
                            return;
                        }
                    }
                }
                game.try_bot_turn().unwrap();
            }
        }
        panic!("no differing move");
    }
}
