//! Thin PyO3 wrapper over `palace::rl`. Feature buffers cross as raw
//! little-endian f32 bytes; `palace_rl` views them with `numpy.frombuffer`.
use palace::rl::{self, Opponent};
use palace::DealSize;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

fn f32_bytes<'py>(py: Python<'py>, v: &[f32]) -> Bound<'py, PyBytes> {
    let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
    PyBytes::new(py, &bytes)
}

fn parse_opponent(name: &str) -> PyResult<Opponent> {
    Opponent::parse(name).ok_or_else(|| PyValueError::new_err(format!("unknown opponent {name:?}")))
}

fn parse_size(cards_per_row: u8) -> PyResult<DealSize> {
    DealSize::new(cards_per_row)
        .filter(|s| matches!(s.get(), 3 | 4))
        .ok_or_else(|| PyValueError::new_err("cards_per_row must be 3 or 4"))
}

fn threads_or_all(threads: usize) -> usize {
    if threads == 0 { std::thread::available_parallelism().map_or(1, |n| n.get()) } else { threads }
}

type ExpertTuple<'py> = (
    Bound<'py, PyBytes>, Bound<'py, PyBytes>, Bound<'py, PyBytes>,
    Vec<usize>, Vec<usize>, Vec<usize>, Bound<'py, PyBytes>, usize,
);

/// Expert games: (obs, privileged, actions, offsets, seats, labels, outcome, games).
#[pyfunction]
#[pyo3(signature = (expert, games, seed = 0, explore = 0.0, threads = 0, cards_per_row = 3))]
fn collect_expert<'py>(
    py: Python<'py>, expert: &str, games: usize, seed: u64, explore: f64, threads: usize, cards_per_row: u8,
) -> PyResult<ExpertTuple<'py>> {
    let kind = parse_opponent(expert)?;
    if kind == Opponent::SelfPlay { return Err(PyValueError::new_err("expert must be a built-in bot")); }
    let size = parse_size(cards_per_row)?;
    let threads = threads_or_all(threads);
    let d = py.detach(|| rl::collect_expert(kind, size, games, seed, explore, threads));
    let b = d.batch;
    Ok((
        f32_bytes(py, &b.obs), f32_bytes(py, &b.privileged), f32_bytes(py, &b.actions),
        b.offsets, b.seats, d.labels, f32_bytes(py, &d.outcome), d.games,
    ))
}

#[pyclass(module = "palace_rl._native", unsendable)]
struct VecEnv {
    inner: rl::VecEnv,
}

#[pymethods]
impl VecEnv {
    #[new]
    #[pyo3(signature = (n, opponent = "self", seed = 0, threads = 0, cards_per_row = 3, duplicate = false, rules = "house"))]
    fn new(n: usize, opponent: &str, seed: u64, threads: usize, cards_per_row: u8, duplicate: bool, rules:&str) -> PyResult<Self> {
        let kind = parse_opponent(opponent)?;
        let size = parse_size(cards_per_row)?;
        let rules=match rules {
            "house"=>palace::RuleSet::House,
            "standard" if cards_per_row==3 && matches!(kind,Opponent::SelfPlay|Opponent::Random|Opponent::Heuristic)=>palace::RuleSet::Standard,
            _=>return Err(PyValueError::new_err("invalid rules, opponent or row size"))
        };
        Ok(Self { inner: rl::VecEnv::with_rules(n, kind, size, seed, threads_or_all(threads), duplicate,rules) })
    }

    fn __len__(&self) -> usize { self.inner.len() }

    /// Open the endgame table; `observe` then also reports its advice.
    fn use_tablebase(&mut self) -> bool { self.inner.use_tablebase() }

    /// End games where the endgame table takes over (training only).
    fn set_table_cutoff(&mut self, on: bool) -> bool { self.inner.set_table_cutoff(on) }

    /// How each game's home seat picks its face-up row: "deep", "random",
    /// or "net" with `path` to a setup network. Re-deals every slot.
    #[pyo3(signature = (mode, path=None, explore=0.5, other=None))]
    fn set_setup(&mut self, mode: &str, path: Option<std::path::PathBuf>, explore: f32,
                 other: Option<std::path::PathBuf>) -> PyResult<()> {
        let net = |p: &std::path::Path| palace::neural_bot::SetupNet::load(p).map(std::sync::Arc::new)
            .ok_or_else(|| PyValueError::new_err("cannot read setup network"));
        let mode = match (mode, path) {
            ("deep", _) => rl::SetupMode::Deep,
            ("random", _) => rl::SetupMode::Random,
            ("net", Some(p)) => rl::SetupMode::Net(net(&p)?),
            ("explore", Some(p)) => rl::SetupMode::Explore(net(&p)?, explore),
            _ => return Err(PyValueError::new_err("mode: deep, random, or net/explore with a path")),
        };
        let other = match other { Some(p) => rl::SetupMode::Net(net(&p)?), None => rl::SetupMode::Deep };
        self.inner.set_setups(mode, other);
        Ok(())
    }

    /// Home seat's setup features of each slot's last finished game.
    fn setup_records<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        f32_bytes(py, &self.inner.setup_records())
    }

    /// (obs bytes, privileged bytes, action bytes, offsets, seats, homes,
    /// table menu index or -1, table value or NaN); the table lists are
    /// empty unless `use_tablebase` succeeded.
    #[allow(clippy::type_complexity)]
    fn observe<'py>(&self, py: Python<'py>) -> (Bound<'py, PyBytes>, Bound<'py, PyBytes>, Bound<'py, PyBytes>, Vec<usize>, Vec<usize>, Vec<usize>, Vec<i64>, Vec<f32>) {
        let b = self.inner.observe();
        (f32_bytes(py, &b.obs), f32_bytes(py, &b.privileged), f32_bytes(py, &b.actions), b.offsets, b.seats, b.homes,
         b.table_choice, b.table_value)
    }

    /// Returns (done, winner, truncated, acting seat, cut, cut seat, cut
    /// value) lists. `winner` is the winning seat, -1 for a draw or a cut,
    /// and only meaningful where `done`.
    #[allow(clippy::type_complexity)]
    fn step(&mut self, py: Python<'_>, choices: Vec<usize>)
        -> PyResult<(Vec<bool>, Vec<i64>, Vec<bool>, Vec<usize>, Vec<bool>, Vec<usize>, Vec<f32>)> {
        if choices.len() != self.inner.len() {
            return Err(PyValueError::new_err("one choice per environment"));
        }
        for (slot, &c) in self.inner.slots.iter().zip(&choices) {
            if c >= slot.view().legal_actions.len() {
                return Err(PyValueError::new_err("choice outside the legal menu"));
            }
        }
        let results = py.detach(|| self.inner.step(&choices));
        Ok((
            results.iter().map(|r| r.done).collect(),
            results.iter().map(|r| r.winner.map_or(-1, |w| w as i64)).collect(),
            results.iter().map(|r| r.truncated).collect(),
            results.iter().map(|r| r.learner_seat).collect(),
            results.iter().map(|r| r.cut).collect(),
            results.iter().map(|r| r.cut_seat).collect(),
            results.iter().map(|r| r.cut_value).collect(),
        ))
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("OBS_DIM", rl::OBS_DIM)?;
    m.add("ACT_DIM", rl::ACT_DIM)?;
    m.add("PRIV_DIM", rl::PRIV_DIM)?;
    m.add("MAX_PLIES", rl::MAX_PLIES)?;
    m.add("SETUP_DIM", rl::SETUP_DIM)?;
    m.add_class::<VecEnv>()?;
    m.add_function(wrap_pyfunction!(collect_expert, m)?)?;
    Ok(())
}
