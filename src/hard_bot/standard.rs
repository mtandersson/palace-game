//! Standard policy and table access for the desktop and headless training.
use crate::bot::{Action, Bot, Observation, StandardMedium};
use crate::neural_bot::NeuralBot;
use crate::standard_open::table::{
    packed::{PackedFile, Recommendation},
    ObsKey,
};
use std::cell::OnceCell;

pub(super) const DEFAULT: &str = "target/palace-tablebase/standard/standard-through-six.packed";
pub(super) const ENV: &str = "PALACE_STANDARD_TABLEBASE";

fn path() -> std::path::PathBuf {
    std::env::var_os(ENV).unwrap_or_else(|| DEFAULT.into()).into()
}

fn lookup(local: Option<&mut PackedFile>, view: &Observation, key: ObsKey) -> Option<Recommendation> {
    if let Some(table) = local {
        return table.lookup(view, key);
    }
    #[cfg(feature = "table-downloads")]
    if let Some(table) = super::download::STANDARD_TABLE.get() {
        return table.try_lock().ok()?.lookup(view, key);
    }
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        crate::standard_open::table::packed::browser::lookup(view, key)
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    None
}

/// Headless runs require an explicit local file and never download one.
pub struct StandardTable(std::sync::Mutex<PackedFile>);

impl StandardTable {
    pub fn open() -> Option<Self> {
        if !cfg!(feature = "zstd") {
            return None;
        }
        PackedFile::open(&path()).map(|file| Self(std::sync::Mutex::new(file)))
    }

    pub fn lookup(&self, view: &Observation) -> Option<(Option<Action>, f32)> {
        let key = ObsKey::from_observation(view)?;
        let hit = self.0.lock().ok()?.lookup(view, key)?;
        Some((hit.action, f32::from(hit.points) / f32::from(crate::standard_open::table::POINT) - 1.0))
    }
}

pub struct StandardBot {
    fallback: Box<dyn Bot>,
    level: &'static str,
    local: Option<PackedFile>,
}

impl StandardBot {
    pub fn open(seed: u64) -> Option<Self> {
        Some(Self::with_policy("Hard", NeuralBot::standard(seed)?))
    }

    pub fn medium(seed: u64) -> Self {
        Self::with_policy("Medium", StandardMedium::new(seed))
    }

    fn with_policy(level: &'static str, policy: impl Bot + 'static) -> Self {
        if cfg!(target_arch = "wasm32") {
            return Self { fallback: Box::new(policy), level, local: None };
        }
        let path = path();
        let local = PackedFile::open(&path);
        if local.is_some() {
            eprintln!("Standard {level} opened packed tablebase at {}", path.display());
        } else if path.exists() || std::env::var_os(ENV).is_some() {
            eprintln!("Standard {level} could not open packed tablebase at {}", path.display());
        }
        Self { fallback: Box::new(policy), level, local }
    }
}

impl Bot for StandardBot {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if let Some(key) = ObsKey::from_observation(view) {
            if let Some(hit) = lookup(self.local.as_mut(), view, key).and_then(|r| r.action) {
                eprintln!("Standard {} used tablebase move {hit:?}", self.level);
                return Some(hit);
            }
        }
        self.fallback.choose(view)
    }
}

#[derive(Default)]
pub(super) struct Score {
    table: OnceCell<Option<PackedFile>>,
    last: Option<(ObsKey, u16)>,
}

impl Score {
    pub(super) fn points(&mut self, view: &Observation) -> Option<u16> {
        let key = ObsKey::from_observation(view)?;
        if cfg!(target_arch = "wasm32") {
            return lookup(None, view, key).map(|r| r.points);
        }
        if let Some((previous, points)) = self.last {
            if previous == key {
                return Some(points);
            }
        }
        self.table.get_or_init(|| PackedFile::open(&path()));
        let points = lookup(self.table.get_mut()?.as_mut(), view, key)?.points;
        self.last = Some((key, points));
        Some(points)
    }
}

#[cfg(all(test, feature = "zstd"))]
mod tests {
    use super::*;
    use crate::{neural_bot::Network, standard_open::table};

    #[test]
    fn fallback_and_observer_score_are_rule_specific() {
        let (view, raw) = table::tests::runtime_fixture();
        let (bytes, _) = table::packed::pack(&raw, table::packed::Mode::Recommend, table::packed::Codec::Zstd, 1).unwrap();
        let path = std::env::temp_dir().join(format!("standard-test-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        assert!(super::super::PackedFile::open(&path).is_none());
        let mut score = Score { table: PackedFile::open(&path).into(), last: None };
        assert_eq!(score.points(&view), Some(table::POINT));
        let mut other = view.clone();
        other.rules = crate::RuleSet::House;
        assert_eq!(score.points(&other), None);
        let mut bot = StandardBot { level: "Hard", fallback: Box::new(NeuralBot::new(Network::embedded().unwrap(), 1)), local: None };
        let mut baseline = NeuralBot::new(Network::embedded().unwrap(), 1);
        assert_eq!(bot.choose(&view), baseline.choose(&view));
        bot.local = PackedFile::open(&path);
        assert_eq!(bot.choose(&view), Some(Action::RevealBlind { slot: 0 }));
        drop((bot, score));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires a qualified Standard network or override and complete Standard table"]
    fn real_standard_move_overrides_network() {
        verify_override(StandardBot::open(42).expect("Standard model"), || NeuralBot::standard(42).unwrap());
    }

    #[test]
    #[ignore = "requires the complete Standard table"]
    fn real_standard_move_overrides_medium() {
        verify_override(StandardBot::medium(42), || StandardMedium::new(42));
    }

    fn verify_override<B: Bot>(mut bot: StandardBot, baseline: impl Fn() -> B) {
        let mut score = super::super::EndgameScore::default();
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
