//! Opponents for both rule sets, the House opening arrangement they use, and
//! their shared endgame tables. Every move is chosen from an observation.
#[cfg(test)]
mod archive_fixture;
#[cfg(feature = "table-downloads")]
pub mod download;
pub(crate) mod search;
mod search_memory;
pub(crate) mod setup;
mod table;
pub use table::{EndgameScore, EndgameTable, TableBot};

use crate::bot::{Bot, StandardMedium};
use crate::neural_bot::NeuralBot;
use crate::observation_open::packed::PackedFile;
use crate::{Card, DealSize, Game, RuleSet};

/// The only supported size presets are the two replayed and qualified ones.
pub fn hard_available(rules: RuleSet, size: DealSize) -> bool {
    rules == RuleSet::House && matches!(size.get(), 3 | 4)
}

// Identical to the qualified stage-four experiment's seed for the desktop seat.
const SEARCH_SEED: u64 = 0xf932_61a0_71a9_f4eb;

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

const MEDIUM: &str = "House Medium";
const HARD: &str = "House Hard";
const NEURAL: &str = "House Neural";

fn archived(seat: usize) -> impl Bot + Send {
    setup::policy(seat)
}

/// The same opening and policy for either seat; only the seed differs.
fn searched(seat: usize) -> impl Bot + Send {
    search::Search::new(setup::policy(seat), if seat == 1 { SEARCH_SEED } else { SEARCH_SEED ^ 0x5eed })
}

fn house_table(name: &str) -> Option<PackedFile> {
    table::open_local(RuleSet::House, name)
}

impl TableBot {
    /// Create a fresh deal with the actual archived bot setup. The human
    /// still controls their unarranged row; all draws are executed by rules.
    /// The trace exposes just the public exchanges and counts, not private draws.
    /// The formerly Hard desktop policy, now selected as Medium.
    pub fn deal_medium(seed: u64, size: DealSize) -> Option<(Game, Self, HardSetupTrace)> {
        hard_available(RuleSet::House, size).then(|| Self::new(MEDIUM, archived(1), house_table(MEDIUM)).deal(seed, size))
    }

    /// The qualified stage-four policy uses the same setup and optional table.
    pub fn deal_hard(seed: u64, size: DealSize) -> Option<(Game, Self, HardSetupTrace)> {
        hard_available(RuleSet::House, size).then(|| Self::new(HARD, searched(1), house_table(HARD)).deal(seed, size))
    }

    /// The reinforcement-learned policy (built in, or `PALACE_NEURAL`) with
    /// Hard's "deep" setup and the optional endgame table. A learned face-up
    /// row is used only when `PALACE_NEURAL_SETUP` names a setup network.
    pub fn deal_neural(seed: u64, size: DealSize) -> Option<(Game, Self, HardSetupTrace)> {
        if !hard_available(RuleSet::House, size) {
            return None;
        }
        let net = NeuralBot::open(seed)?;
        // Deep's face-up row unless a setup network was asked for: the learned
        // row only helped against the network itself, not Medium or Hard.
        let setup = crate::neural_bot::setup_path().and_then(|p| crate::neural_bot::SetupNet::load(&p));
        let n = size.get();
        let mut pick = |hand: &[Card], open: &[Card], deep: Vec<Card>| match &setup {
            Some(s) => crate::rl::best_row(s, hand, open, deep, n),
            None => deep,
        };
        Some(Self::new(NEURAL, net, house_table(NEURAL)).deal_with_row(seed, size, &mut pick))
    }

    fn deal(self, seed: u64, size: DealSize) -> (Game, Self, HardSetupTrace) {
        self.deal_with_row(seed, size, &mut |_, _, row| row)
    }

    fn deal_with_row(self, seed: u64, size: DealSize, pick: RowChoice<'_>) -> (Game, Self, HardSetupTrace) {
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
        (game, self, trace)
    }

    /// Medium (archived policy) for either seat, without the endgame table.
    /// For headless self-play and evaluation; pair with `two_seat_deal`.
    pub fn medium_for_seat(seat: usize) -> Self {
        Self::new(MEDIUM, archived(seat), None)
    }

    /// Hard (searched policy) for either seat, without the endgame table.
    pub fn hard_for_seat(seat: usize) -> Self {
        Self::new(HARD, searched(seat), None)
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
        Some(Self::new(HARD, searched(seat), Some(house_table(HARD)?)))
    }

    /// Standard has an ordinary opening, so these play any Standard deal.
    pub fn standard_medium(seed: u64) -> Self {
        const NAME: &str = "Standard Medium";
        Self::new(NAME, StandardMedium::new(seed), table::open_local(RuleSet::Standard, NAME))
    }

    /// The learned Standard policy, which the game calls Hard. `None` if its
    /// network cannot be loaded.
    pub fn standard_neural(seed: u64) -> Option<Self> {
        const NAME: &str = "Standard Hard";
        Some(Self::new(NAME, NeuralBot::standard(seed)?, table::open_local(RuleSet::Standard, NAME)))
    }
}

/// Takes over a started player seat without redealing or changing its setup.
/// The existing learned policies are strongest for their qualified rules and
/// row sizes; unsupported House sizes use the original Easy policy.
pub struct PlayerBot {
    label: &'static str,
    neural: Option<NeuralBot>,
    fallback: Option<Box<dyn Bot + Send>>,
    local: Option<PackedFile>,
}

/// The policy is advanced over the same observation by the trusted client.
pub struct PlayerDecision(Decision);
enum Decision {
    Ready(Option<crate::bot::Action>),
    Neural(crate::neural_bot::NeuralDecision),
}

impl PlayerBot {
    pub fn new(rules: RuleSet, size: DealSize, seed: u64) -> Self {
        let (label, neural, fallback): (_, _, Option<Box<dyn Bot + Send>>) = match rules {
            RuleSet::Standard => match NeuralBot::standard(seed)
                .or_else(|| crate::neural_bot::Network::standard_embedded().map(|net| NeuralBot::new(net, seed)))
            {
                Some(bot) => ("Hard (Neural)", Some(bot), None),
                None => ("Easy", None, Some(Box::new(crate::bot::HeuristicBot::new(seed)))),
            },
            RuleSet::House if hard_available(rules, size) => {
                match NeuralBot::open(seed).or_else(|| crate::neural_bot::Network::embedded().map(|net| NeuralBot::new(net, seed))) {
                    Some(bot) => ("Neural", Some(bot), None),
                    None if !cfg!(target_arch = "wasm32") => ("Hard", None, Some(Box::new(searched(0)))),
                    None => ("Medium", None, Some(Box::new(archived(0)))),
                }
            }
            RuleSet::House => ("Easy", None, Some(Box::new(crate::bot::HeuristicBot::new(seed)))),
        };
        let local = (label != "Easy").then(|| table::open_local(rules, "Player takeover")).flatten();
        Self { label, neural, fallback, local }
    }

    pub fn label(&self) -> &'static str {
        self.label
    }

    pub fn begin(&mut self, view: &crate::bot::Observation) -> PlayerDecision {
        use crate::observation_open::ObsKey;
        let ready = if self.label != "Easy" {
            ObsKey::from_observation(view).and_then(|key| table::lookup(self.local.as_mut(), view, key)).and_then(|hit| hit.action)
        } else {
            None
        };
        if let Some(action) = ready {
            return PlayerDecision(Decision::Ready(Some(action)));
        }
        if view.legal_actions.len() <= 1 {
            return PlayerDecision(Decision::Ready(view.legal_actions.first().cloned()));
        }
        if let Some(net) = &self.neural {
            PlayerDecision(Decision::Neural(net.begin(view)))
        } else {
            PlayerDecision(Decision::Ready(self.fallback.as_mut().and_then(|bot| bot.choose(view))))
        }
    }

    /// Outer None means computation is still pending. The browser can score
    /// a bounded number of actions each frame without blocking on every move.
    pub fn step(
        &mut self,
        view: &crate::bot::Observation,
        pending: &mut PlayerDecision,
        budget: usize,
    ) -> Option<Option<crate::bot::Action>> {
        match &mut pending.0 {
            Decision::Ready(action) => Some(action.take()),
            Decision::Neural(progress) => self.neural.as_mut().expect("neural decision has its policy").step(view, progress, budget),
        }
    }
}

impl Bot for PlayerBot {
    fn choose(&mut self, view: &crate::bot::Observation) -> Option<crate::bot::Action> {
        let mut progress = self.begin(view);
        self.step(view, &mut progress, usize::MAX).flatten()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takeover_uses_qualified_policies_and_incremental_decisions_match_normal_play() {
        use crate::bot::Bot;
        for (rules, size, label) in [
            (RuleSet::Standard, DealSize::STANDARD, "Hard (Neural)"),
            (RuleSet::House, DealSize::new(4).unwrap(), "Neural"),
            (RuleSet::House, DealSize::new(5).unwrap(), "Easy"),
        ] {
            let mut game = Game::with_rules(42, rules, size);
            game.start();
            // Use the same seed and policy for the cooperative and ordinary
            // paths; the decision must be legal and the logits identical.
            let mut usual = PlayerBot::new(rules, size, 71);
            let mut sliced = PlayerBot::new(rules, size, 71);
            assert_eq!(usual.label(), label);
            for _ in 0..8 {
                if game.is_finished() {
                    break;
                }
                let view = game.observation();
                let mut pending = sliced.begin(&view);
                let action = loop {
                    if let Some(action) = sliced.step(&view, &mut pending, 1) {
                        break action.unwrap();
                    }
                };
                assert_eq!(Some(action.clone()), usual.choose(&view));
                assert!(view.legal_actions.contains(&action));
                assert!(game.apply_action(&action));
            }
        }
    }

    #[test]
    fn searched_and_archived_share_only_the_setup_and_optional_table() {
        for n in [3, 4] {
            let size = DealSize::new(n).unwrap();
            let (mut game, mut hard, trace) = TableBot::hard_for_seat(1).deal(211, size);
            let (medium, _, medium_trace) = TableBot::medium_for_seat(1).deal(211, size);
            assert_eq!(trace, medium_trace);
            assert_eq!(game.observation(), medium.observation());
            assert_eq!(hard.name, HARD);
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
                let (mut current, mut bot, trace) = TableBot::medium_for_seat(1).deal(seed, size);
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
                let mut reference_bot = setup::policy(1);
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
                let (g, _, trace) = TableBot::medium_for_seat(1).deal(seed, DealSize::new(n).unwrap());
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
            assert!(TableBot::deal_medium(1, DealSize::new(n).unwrap()).is_none());
        }
    }
}
