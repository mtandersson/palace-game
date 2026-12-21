//! Standard uses the same canonical row encoding but distinct file signatures.
const STANDARD_TABLE: bool = true;
#[allow(dead_code)]
#[path = "observation_open.rs"]
pub mod table;
static PREVIOUS: [std::sync::OnceLock<table::Table>; 6] = [const { std::sync::OnceLock::new() }; 6];
pub static HITS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Install an already validated smaller layer before computing the next one.
pub fn install(live: usize, table: table::Table) {
    assert!(PREVIOUS[live].set(table).is_ok());
}

pub(crate) fn continuation(game: &crate::Game) -> Option<crate::bot::Action> {
    if !game.pile.is_empty() {
        return None;
    }
    let n = 52 - game.discarded.len();
    let table = PREVIOUS.get(n)?.get()?;
    let result = table.lookup(&game.observation())?;
    HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Some(result.action)
}
