//! The reinforcement-learned policy (see RL_PLAN.md), run on the CPU.
//!
//! Weights come from `rl/export.py`. The network scores each legal action
//! from the acting seat's public observation only:
//! `logit(a) = <f(state), g(action)> / sqrt(h) + b(action)`.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::bot::{Action, Bot, Observation};
use crate::rl::{encode_action, encode_observation, ACT_DIM, OBS_DIM};

/// The shipped network (`rl/export.py --half`), built into the binary so the
/// packaged app needs no extra files. Its input layout is tied to this build's
/// encoders, so it ships with the code rather than being downloaded.
pub static EMBEDDED: &[u8] = include_bytes!("../assets/neural/palace.palnet");

/// `PALACE_NEURAL`: a weights file to use in place of the built-in network
/// (for trying a new checkpoint without rebuilding).
pub fn weights_path() -> Option<PathBuf> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    std::env::var_os("PALACE_NEURAL").map(PathBuf::from)
}

/// `PALACE_NEURAL_SETUP`: an optional setup network for the face-up row.
/// Unset, the Neural opponent uses Hard's deep setup.
pub fn setup_path() -> Option<PathBuf> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    std::env::var_os("PALACE_NEURAL_SETUP").map(PathBuf::from)
}

/// IEEE 754 half precision to f32.
fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x3ff) as u32;
    let bits = match exp {
        0 if frac == 0 => sign,
        0 => {
            // Subnormal: normalize the fraction.
            let shift = frac.leading_zeros() - 21;
            sign | ((113 - shift) << 23) | (((frac << shift) & 0x3ff) << 13)
        }
        0x1f => sign | 0x7f80_0000 | (frac << 13),
        _ => sign | ((exp + 112) << 23) | (frac << 13),
    };
    f32::from_bits(bits)
}

#[derive(Clone)]
struct Linear {
    inp: usize,
    out: usize,
    weight: Vec<f32>, // [out, inp], row-major
    bias: Vec<f32>,
}

impl Linear {
    fn apply(&self, x: &[f32], relu: bool) -> Vec<f32> {
        debug_assert_eq!(x.len(), self.inp);
        (0..self.out)
            .map(|o| {
                let row = &self.weight[o * self.inp..(o + 1) * self.inp];
                let v = row.iter().zip(x).map(|(w, x)| w * x).sum::<f32>() + self.bias[o];
                if relu {
                    v.max(0.)
                } else {
                    v
                }
            })
            .collect()
    }
}

/// The exported network's weights.
#[derive(Clone)]
pub struct Network {
    hidden: usize,
    state: Vec<Linear>,
    action: Vec<Linear>,
    action_out: Linear,
}

impl Network {
    pub(crate) fn standard_embedded() -> Option<Self> {
        Self::parse(include_bytes!("../assets/neural/standard.palnet"))
    }

    pub fn load(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        Self::parse(&bytes)
    }

    /// The built-in network.
    pub fn embedded() -> Option<Self> {
        Self::parse(EMBEDDED)
    }

    /// `PALACE_NEURAL` if set, else the built-in network.
    pub fn open() -> Option<Self> {
        match weights_path() {
            Some(path) => Self::load(&path),
            None => Self::embedded(),
        }
    }

    /// `PALNET1` holds f32 tensors, `PALNET2` the same layout in f16.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (body, half) = match bytes.strip_prefix(b"PALNET1\0") {
            Some(body) => (body, false),
            None => (bytes.strip_prefix(b"PALNET2\0")?, true),
        };
        let u32_at = |i: usize| -> Option<usize> { Some(u32::from_le_bytes(body.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize) };
        let (hidden, layers, obs, act) = (u32_at(0)?, u32_at(1)?, u32_at(2)?, u32_at(3)?);
        if obs != OBS_DIM || act != ACT_DIM || hidden == 0 || layers == 0 {
            return None;
        }
        let data = body.get(16..)?;
        let mut floats: Box<dyn Iterator<Item = f32>> = if half {
            if data.len() % 2 != 0 {
                return None;
            }
            Box::new(data.as_chunks::<2>().0.iter().map(|c| f16_to_f32(u16::from_le_bytes([c[0], c[1]]))))
        } else {
            if data.len() % 4 != 0 {
                return None;
            }
            Box::new(data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])))
        };
        let mut take = |inp: usize, out: usize| -> Option<Linear> {
            let weight: Vec<f32> = floats.by_ref().take(inp * out).collect();
            let bias: Vec<f32> = floats.by_ref().take(out).collect();
            (weight.len() == inp * out && bias.len() == out).then_some(Linear { inp, out, weight, bias })
        };
        let tower = |first: usize, take: &mut dyn FnMut(usize, usize) -> Option<Linear>| -> Option<Vec<Linear>> {
            (0..layers).map(|i| take(if i == 0 { first } else { hidden }, hidden)).collect()
        };
        let state = tower(obs, &mut take)?;
        let action = tower(act, &mut take)?;
        let action_out = take(hidden, hidden + 1)?;
        if floats.next().is_some() {
            return None;
        }
        Some(Self { hidden, state, action, action_out })
    }

    fn embed(layers: &[Linear], x: &[f32]) -> Vec<f32> {
        layers.iter().fold(x.to_vec(), |x, l| l.apply(&x, true))
    }

    fn state_embedding(&self, view: &Observation) -> Vec<f32> {
        let mut obs = [0f32; OBS_DIM];
        encode_observation(view, &mut obs);
        Self::embed(&self.state, &obs)
    }

    fn action_logit(&self, view: &Observation, action: &Action, state: &[f32]) -> f32 {
        let mut feat = [0f32; ACT_DIM];
        encode_action(view, action, &mut feat);
        let e = self.action_out.apply(&Self::embed(&self.action, &feat), false);
        e[..self.hidden].iter().zip(state).map(|(a, b)| a * b).sum::<f32>() / (self.hidden as f32).sqrt() + e[self.hidden]
    }

    /// One logit per legal action of `view`.
    pub fn logits(&self, view: &Observation) -> Vec<f32> {
        let state = self.state_embedding(view);
        view.legal_actions.iter().map(|action| self.action_logit(view, action, &state)).collect()
    }
}

/// A learned value for a setup choice: `value(encode_setup(...))` estimates
/// the final result for the seat. Format: b"PALSET1\0", u32 hidden, u32
/// layers, u32 input dim, then f32 layers (weight [out,in], bias) and a
/// final [1, hidden] layer, as written by `rl/train_setup.py`.
#[derive(Clone)]
pub struct SetupNet {
    layers: Vec<Linear>,
    out: Linear,
}

impl SetupNet {
    pub fn load(path: &Path) -> Option<Self> {
        Self::parse(&std::fs::read(path).ok()?)
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let body = bytes.strip_prefix(b"PALSET1\0")?;
        let u32_at = |i: usize| -> Option<usize> { Some(u32::from_le_bytes(body.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize) };
        let (hidden, layers, dim) = (u32_at(0)?, u32_at(1)?, u32_at(2)?);
        if dim != crate::rl::SETUP_DIM || hidden == 0 || layers == 0 {
            return None;
        }
        let mut floats = body.get(12..)?.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        let mut take = |inp: usize, out: usize| -> Option<Linear> {
            let weight: Vec<f32> = floats.by_ref().take(inp * out).collect();
            let bias: Vec<f32> = floats.by_ref().take(out).collect();
            (weight.len() == inp * out && bias.len() == out).then_some(Linear { inp, out, weight, bias })
        };
        let hidden_layers = (0..layers).map(|i| take(if i == 0 { dim } else { hidden }, hidden)).collect::<Option<Vec<_>>>()?;
        let out = take(hidden, 1)?;
        if floats.next().is_some() {
            return None;
        }
        Some(Self { layers: hidden_layers, out })
    }

    pub fn value(&self, x: &[f32]) -> f32 {
        self.out.apply(&Network::embed(&self.layers, x), false)[0]
    }
}

/// Greedy play with the repetition guard used in every evaluation: on a
/// position this seat has already seen this game (judged from its own
/// encoded observation), sample from the policy instead of taking the
/// argmax, so deterministic play cannot cycle forever.
pub struct NeuralBot {
    net: Network,
    seen: HashSet<Vec<u32>>,
    rng: u64,
}

impl NeuralBot {
    pub fn new(net: Network, seed: u64) -> Self {
        Self { net, seen: HashSet::new(), rng: seed | 1 }
    }

    /// `PALACE_NEURAL` if set, else the built-in network.
    pub fn open(seed: u64) -> Option<Self> {
        Network::open().map(|net| Self::new(net, seed))
    }

    pub fn standard(seed: u64) -> Option<Self> {
        let net = if cfg!(target_arch = "wasm32") {
            Network::standard_embedded()
        } else if let Some(path) = std::env::var_os("PALACE_NEURAL_STANDARD") {
            Network::load(Path::new(&path))
        } else {
            Network::standard_embedded()
        };
        net.map(|n| Self::new(n, seed))
    }

    pub fn available() -> bool {
        Network::open().is_some()
    }

    fn uniform(&mut self) -> f32 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// A pending decision can score a few legal actions per rendered frame.
/// The snapshot stays unchanged until the controller validates the result.
pub(crate) struct NeuralDecision {
    state: Vec<f32>,
    logits: Vec<f32>,
}

impl NeuralBot {
    pub(crate) fn begin(&self, view: &Observation) -> NeuralDecision {
        NeuralDecision { state: self.net.state_embedding(view), logits: Vec::with_capacity(view.legal_actions.len()) }
    }

    pub(crate) fn step(&mut self, view: &Observation, pending: &mut NeuralDecision, budget: usize) -> Option<Option<Action>> {
        if view.legal_actions.len() <= 1 {
            return Some(view.legal_actions.first().cloned());
        }
        let start = pending.logits.len();
        for action in view.legal_actions.iter().skip(start).take(budget.max(1)) {
            pending.logits.push(self.net.action_logit(view, action, &pending.state));
        }
        (pending.logits.len() == view.legal_actions.len()).then(|| self.pick(view, &pending.logits))
    }

    fn pick(&mut self, view: &Observation, logits: &[f32]) -> Option<Action> {
        let mut obs = [0f32; OBS_DIM];
        encode_observation(view, &mut obs);
        let key: Vec<u32> = std::iter::once(view.seat as u32).chain(obs.iter().map(|x| x.to_bits())).collect();
        let repeated = !self.seen.insert(key);
        let best = logits.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i)?;
        let pick = if repeated {
            let top = logits[best];
            let weights: Vec<f32> = logits.iter().map(|l| (l - top).exp()).collect();
            let mut r = self.uniform() * weights.iter().sum::<f32>();
            weights
                .iter()
                .position(|w| {
                    r -= w;
                    r <= 0.
                })
                .unwrap_or(best)
        } else {
            best
        };
        view.legal_actions.get(pick).cloned()
    }
}

impl Bot for NeuralBot {
    fn choose(&mut self, view: &Observation) -> Option<Action> {
        if view.legal_actions.len() <= 1 {
            return view.legal_actions.first().cloned();
        }
        let logits = self.net.logits(view);
        self.pick(view, &logits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hard_bot::{two_seat_deal, TableBot},
        DealSize,
    };

    fn tiny() -> Network {
        let (h, layers) = (8usize, 2usize);
        let mut bytes = b"PALNET1\0".to_vec();
        for v in [h, layers, OBS_DIM, ACT_DIM] {
            bytes.extend((v as u32).to_le_bytes());
        }
        let mut n = 0u32;
        let mut push = |count: usize, bytes: &mut Vec<u8>| {
            for _ in 0..count {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
                bytes.extend((((n >> 16) % 200) as f32 / 1000. - 0.1).to_le_bytes());
            }
        };
        for first in [OBS_DIM, ACT_DIM] {
            for i in 0..layers {
                let inp = if i == 0 { first } else { h };
                push(inp * h + h, &mut bytes);
            }
        }
        push(h * (h + 1) + h + 1, &mut bytes);
        Network::parse(&bytes).expect("valid tiny network")
    }

    #[test]
    fn rejects_truncated_or_foreign_files() {
        assert!(Network::parse(b"nope").is_none());
        let mut bytes = b"PALNET1\0".to_vec();
        for v in [8u32, 2, OBS_DIM as u32, ACT_DIM as u32] {
            bytes.extend(v.to_le_bytes());
        }
        assert!(Network::parse(&bytes).is_none());
    }

    #[test]
    fn plays_legal_moves_to_the_end_against_medium() {
        for seed in 0..20 {
            let mut game = two_seat_deal(seed, DealSize::new(3).unwrap()).unwrap();
            let mut net = NeuralBot::new(tiny(), seed);
            let mut medium = TableBot::medium_for_seat(1);
            let mut plies = 0;
            while !game.is_finished() && plies < 2000 {
                if game.turn == 0 {
                    game.bot_turn_with(&mut net).unwrap();
                } else {
                    game.bot_turn_with(&mut medium).unwrap();
                }
                plies += 1;
            }
        }
    }

    #[test]
    fn sliced_neural_decisions_match_normal_choices_including_repetitions() {
        for (rules, size) in [(crate::RuleSet::Standard, DealSize::STANDARD), (crate::RuleSet::House, DealSize::new(4).unwrap())] {
            let mut game = crate::Game::with_rules(21, rules, size);
            game.start();
            let network =
                || if rules == crate::RuleSet::Standard { Network::standard_embedded().unwrap() } else { Network::embedded().unwrap() };
            let mut normal = NeuralBot::new(network(), 71);
            let mut cooperative = NeuralBot::new(network(), 71);
            for _ in 0..5 {
                if game.is_finished() {
                    break;
                }
                let view = game.observation();
                // Repeated visits exercise the seeded sampling guard too.
                let mut last = None;
                for budget in [1, 4, 2] {
                    let mut pending = cooperative.begin(&view);
                    let result = loop {
                        if let Some(action) = cooperative.step(&view, &mut pending, budget) {
                            break action;
                        }
                    };
                    assert_eq!(result, normal.choose(&view));
                    last = result;
                }
                assert!(game.apply_action(&last.expect("a legal decision")));
            }
        }
    }

    #[test]
    fn converts_half_precision() {
        for (h, f) in [
            (0x0000u16, 0.),
            (0x3c00, 1.),
            (0xc000, -2.),
            (0x3555, 0.333_251_95),
            (0x7bff, 65504.),
            (0x0001, 5.960_464_5e-8),
            (0x03ff, 6.097_555e-5),
            (0x8400, -6.103_515_6e-5),
        ] {
            assert_eq!(f16_to_f32(h), f, "{h:#06x}");
        }
        assert_eq!(f16_to_f32(0x7c00), f32::INFINITY);
        assert!(f16_to_f32(0x7e00).is_nan());
    }

    #[test]
    fn built_in_network_loads_and_plays_against_medium() {
        let net = Network::embedded().expect("assets/neural/palace.palnet parses");
        assert_eq!(net.hidden, 512);
        let mut wins = 0;
        for seed in 0..10 {
            let mut game = two_seat_deal(seed, DealSize::new(3).unwrap()).unwrap();
            let mut bot = NeuralBot::new(Network::embedded().unwrap(), seed);
            let mut medium = TableBot::medium_for_seat(1);
            let mut plies = 0;
            while !game.is_finished() && plies < 2000 {
                if game.turn == 0 {
                    game.bot_turn_with(&mut bot).unwrap();
                } else {
                    game.bot_turn_with(&mut medium).unwrap();
                }
                plies += 1;
            }
            wins += usize::from(game.winner == Some(0));
        }
        // It beats Medium about 4 games in 5; even a bad draw of 10 deals wins some.
        assert!(wins >= 4, "built-in network won only {wins} of 10 against Medium");
    }
}
