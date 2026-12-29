//! Throughput and baseline benchmark for the RL environment.
//!
//! cargo run --release --no-default-features --bin palace-rl-bench -- [games] [threads]
//! cargo run --release --no-default-features --bin palace-rl-bench -- duel <a> <b> <deals> <threads>
//!   bots: random, easy, medium, hard, hard-table, neural; each deal is played twice
//!   (hard-table needs `--features zstd` and PALACE_TABLEBASE or the default path)
//! cargo run --release --no-default-features --bin palace-rl-bench -- standard medium <easy|network-path> <first-seed> <deals>
use palace::bot::{Bot, StandardMedium};
use palace::hard_bot::{two_seat_deal, TableBot};
use palace::rl::{Opponent, RandomBot, VecEnv, ACT_DIM, OBS_DIM, PRIV_DIM};
use palace::{bot::HeuristicBot, DealSize};
use std::time::Instant;

/// Cards per row: `PALACE_BENCH_SIZE`, default 3.
fn size() -> DealSize {
    DealSize::new(std::env::var("PALACE_BENCH_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(3)).unwrap()
}

fn make(kind: &str, seat: usize, seed: u64) -> Box<dyn Bot + Send> {
    match kind {
        "random" => Box::new(RandomBot(seed | 1)),
        "easy" => Box::new(HeuristicBot::new(seed)),
        "medium" => Box::new(TableBot::medium_for_seat(seat)),
        "hard" => Box::new(TableBot::hard_for_seat(seat)),
        "hard-table" => Box::new(TableBot::hard_with_tablebase_for_seat(seat).expect("endgame table")),
        "neural" => Box::new(palace::neural_bot::NeuralBot::open(seed).expect("neural weights: built in, or PALACE_NEURAL")),
        _ => panic!("unknown bot {kind}"),
    }
}

#[derive(Default, Clone, Copy)]
struct Tally {
    wins: [u64; 2],
    draws: u64,
    plies: u64,
    max_menu: usize,
    games: u64,
    pick: [Pickups; 2],
}

/// Pile pickups by one bot: `[stock left, stock empty]`. Voluntary means
/// another action (a play or a gamble) was legal.
#[derive(Default, Clone, Copy)]
struct Pickups {
    voluntary: [u64; 2],
    forced: [u64; 2],
    cards: [u64; 2],
}

impl Pickups {
    fn add(self, o: Self) -> Self {
        let f = |a: [u64; 2], b: [u64; 2]| [a[0] + b[0], a[1] + b[1]];
        Self { voluntary: f(self.voluntary, o.voluntary), forced: f(self.forced, o.forced), cards: f(self.cards, o.cards) }
    }
}

/// Duplicate deals: each seed is played twice with the bots' seats swapped.
/// `wins[0]` counts bot `a`, `wins[1]` bot `b`.
fn duel(a: &str, b: &str, seeds: u64, threads: usize) -> Tally {
    let per = seeds.div_ceil(threads as u64);
    let parts: Vec<Tally> = std::thread::scope(|s| {
        (0..threads as u64)
            .map(|t| {
                s.spawn(move || {
                    let mut tally = Tally::default();
                    for seed in t * per..((t + 1) * per).min(seeds) {
                        for a_seat in [0, 1] {
                            let mut g = two_seat_deal(seed, size()).unwrap();
                            let mut bots = [make(a, a_seat, seed), make(b, 1 - a_seat, seed ^ 0x55)];
                            if a_seat == 1 {
                                bots.swap(0, 1);
                            }
                            let mut plies = 0;
                            while !g.is_finished() && plies < palace::rl::MAX_PLIES {
                                tally.max_menu = tally.max_menu.max(g.legal_actions().len());
                                let legal = g.legal_actions();
                                let (seat, pile, late) = (g.turn, g.pile.len() as u64, usize::from(g.stock.is_empty()));
                                let action = g.bot_turn_with(bots[seat].as_mut()).unwrap();
                                if action == palace::bot::Action::PickUp {
                                    let p = &mut tally.pick[usize::from(seat != a_seat)];
                                    if legal.iter().any(|a| *a != palace::bot::Action::PickUp) {
                                        p.voluntary[late] += 1
                                    } else {
                                        p.forced[late] += 1
                                    }
                                    p.cards[late] += pile;
                                }

                                plies += 1;
                            }
                            tally.plies += u64::from(plies);
                            tally.games += 1;
                            match g.winner {
                                Some(w) => tally.wins[usize::from(w != a_seat)] += 1,
                                None => tally.draws += 1,
                            }
                        }
                    }
                    tally
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect()
    });
    parts.into_iter().fold(Tally::default(), |x, y| Tally {
        wins: [x.wins[0] + y.wins[0], x.wins[1] + y.wins[1]],
        draws: x.draws + y.draws,
        plies: x.plies + y.plies,
        max_menu: x.max_menu.max(y.max_menu),
        games: x.games + y.games,
        pick: [x.pick[0].add(y.pick[0]), x.pick[1].add(y.pick[1])],
    })
}

fn report(a: &str, b: &str, seeds: u64, threads: usize) {
    let t = Instant::now();
    let r = duel(a, b, seeds, threads);
    let secs = t.elapsed().as_secs_f64();
    let n = r.games as f64;
    let score = (r.wins[0] as f64 + 0.5 * r.draws as f64) / n;
    let se = (score * (1. - score) / n).sqrt();
    println!(
        "{a:>6} vs {b:<6} {:>7} games {:>9.0} games/s  {a} score {:.3} ±{:.3}  W/L/D {}/{}/{}  plies/game {:.1}  max menu {}",
        r.games,
        n / secs,
        score,
        1.96 * se,
        r.wins[0],
        r.wins[1],
        r.draws,
        r.plies as f64 / n,
        r.max_menu,
    );
    for (name, p) in [(a, r.pick[0]), (b, r.pick[1])] {
        let per = |x: u64| x as f64 / n;
        println!(
            "  {name:>10} pickups/game  stock left: {:.2} voluntary + {:.2} forced, {:.1} cards   stock empty: {:.2} voluntary + {:.2} forced, {:.1} cards",
            per(p.voluntary[0]), per(p.forced[0]), per(p.cards[0]), per(p.voluntary[1]), per(p.forced[1]), per(p.cards[1]),
        );
    }
}

// Medium and neural policies can use the same endgame table in paired
// comparisons. The Easy opponent remains the unassisted game policy.
struct StandardSeat<'a> {
    policy: Box<dyn Bot>,
    table: Option<&'a palace::hard_bot::EndgameTable>,
    hits: usize,
}

impl Bot for StandardSeat<'_> {
    fn choose(&mut self, view: &palace::bot::Observation) -> Option<palace::bot::Action> {
        if let Some((Some(action), _)) = self.table.and_then(|table| table.lookup(view)) {
            self.hits += 1;
            return Some(action);
        }
        self.policy.choose(view)
    }
}

// Emit one row per independent deal, keeping both seat outcomes together.
fn standard_duel(args: &[String]) {
    use palace::neural_bot::{Network, NeuralBot};
    let use_table = args.get(6).is_some_and(|s| s == "--table");
    let start: u64 = args[4].parse().unwrap();
    let count: u64 = args[5].parse().unwrap();
    let workers = std::thread::available_parallelism().unwrap().get() as u64;
    let load = |path: &str| if path == "house" { Network::embedded() } else { Network::load(path.as_ref()) }.expect("network");
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let load = &load;
            scope.spawn(move || {
                let table =
                    use_table.then(|| palace::hard_bot::EndgameTable::open(palace::RuleSet::Standard).expect("Standard table unavailable"));
                let a = (args[2] != "medium").then(|| load(&args[2]));
                let b = (args[3] != "easy").then(|| load(&args[3]));
                for i in (worker..count).step_by(workers as usize) {
                    let seed = start + i;
                    let mut results = [0; 2];
                    let mut truncated = 0;
                    let mut hits = 0;
                    for (home, result) in results.iter_mut().enumerate() {
                        let mut game = palace::rl::standard_deal(seed);
                        let policy: Box<dyn Bot> = match &a {
                            Some(net) => Box::new(NeuralBot::new(net.clone(), seed ^ 0x1234)),
                            None => Box::new(StandardMedium::new(seed)),
                        };
                        let mut candidate = StandardSeat { policy, table: table.as_ref(), hits: 0 };
                        let mut opponent = b.as_ref().map(|net| StandardSeat {
                            policy: Box::new(NeuralBot::new(net.clone(), seed ^ 0xabcd)),
                            table: table.as_ref(),
                            hits: 0,
                        });
                        for _ in 0..palace::rl::MAX_PLIES {
                            if game.is_finished() {
                                break;
                            }
                            if game.turn == home {
                                game.bot_turn_with(&mut candidate)
                            } else if let Some(bot) = opponent.as_mut() {
                                game.bot_turn_with(bot)
                            } else {
                                game.try_bot_turn()
                            }
                            .unwrap();
                        }
                        hits += candidate.hits;
                        truncated += usize::from(!game.is_finished());
                        *result = game.winner.map_or(1, |w| if w == home { 2 } else { 0 });
                    }
                    if use_table {
                        println!("{seed} {} {} {truncated} {hits}", results[0], results[1]);
                    } else {
                        println!("{seed} {} {} {truncated}", results[0], results[1]);
                    }
                }
            });
        }
    });
}

fn main() {
    let argv: Vec<_> = std::env::args().collect();
    if argv.get(1).is_some_and(|s| s == "standard") {
        return standard_duel(&argv);
    }
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("duel") {
        let deals = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(500);
        let threads = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(8);
        report(&args[2], &args[3], deals, threads);
        return;
    }
    let seeds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let threads: usize =
        args.get(2).and_then(|s| s.parse().ok()).unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    println!("House, 3 per row, deep opening for both seats, {threads} threads, duplicate deals");
    println!("dims: obs {OBS_DIM}, action {ACT_DIM}, privileged {PRIV_DIM}");

    report("random", "random", seeds, threads);
    report("easy", "easy", seeds, threads);
    report("easy", "random", seeds, threads);
    report("medium", "easy", seeds / 10, threads);
    report("hard", "medium", (seeds / 200).max(16), threads);

    // Environment stepping including all feature encoding (what training sees).
    let n = 1024;
    let mut env = VecEnv::new(n, Opponent::SelfPlay, size(), 1 << 40, threads);
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let (mut steps, mut games, mut actions) = (0u64, 0u64, 0u64);
    let t = Instant::now();
    while t.elapsed().as_secs_f64() < 5. {
        let b = env.observe();
        actions += b.offsets[n] as u64;
        let picks: Vec<usize> = (0..n)
            .map(|i| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                (rng % (b.offsets[i + 1] - b.offsets[i]) as u64) as usize
            })
            .collect();
        games += env.step(&picks).iter().filter(|r| r.done).count() as u64;
        steps += n as u64;
    }
    let secs = t.elapsed().as_secs_f64();
    println!(
        "VecEnv self-play (random picks, n={n}): {:.0} decisions/s, {:.0} games/s, {:.1} legal actions/decision",
        steps as f64 / secs,
        games as f64 / secs,
        actions as f64 / steps as f64,
    );
}
