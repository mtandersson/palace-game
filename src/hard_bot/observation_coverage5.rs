use super::setup::{fixture, policy};
use crate::observation_table5::{ObsKey, Table};

#[test]
#[ignore]
fn count_natural_coverage() {
    let bin = std::env::var("PALACE_OBS_TABLE").expect("path to generated table");
    let table = Table::open(std::fs::read(bin).unwrap()).unwrap();
    for n in [3, 4] {
        let (
            mut qualifying,
            mut hit,
            mut discovered,
            mut stockless,
            mut reserve_empty,
            mut clear_epoch,
            mut hidden_hits,
        ) = (0, 0, 0, 0, 0, 0, 0);
        let mut games = 0;
        let mut caps = 0;
        let mut unique = std::collections::BTreeSet::new();
        for seed in 18001..18065 {
            let (mut g, _) = fixture(seed, n, ["deep"; 2]);
            let mut bots = [policy("deep", 0), policy("deep", 1)];
            let mut saw = false;
            for _ in 0..384 {
                if g.is_finished() {
                    break;
                }
                if 52 - g.discarded_count() <= 5 {
                    qualifying += 1;
                    if g.stock.is_empty() {
                        stockless += 1;
                        if g.players.iter().all(|p| p.open.is_empty()) {
                            reserve_empty += 1;
                            if g.pile.is_empty() {
                                clear_epoch += 1;
                            }
                        }
                    }
                    let v = g.observation();
                    if let Some(k) = ObsKey::from_observation(&v) {
                        discovered += 1;
                        if table.lookup(&v).is_some() {
                            hit += 1;
                            unique.insert(k);
                            saw = true;
                            if v.players.iter().any(|p| p.hidden_count > 0) {
                                hidden_hits += 1;
                            }
                        }
                    }
                }
                g.bot_turn_with(&mut bots[g.turn]).unwrap();
            }
            if saw {
                games += 1;
            }
            if !g.is_finished() {
                caps += 1;
            }
        }
        println!("size={n} deals=64 any-five-live={qualifying} stockless={stockless} stockless-openempty={reserve_empty} same-empty-pile={clear_epoch} supported={discovered} hits={hit} games-with-hit={games} hidden-hits={hidden_hits} unique={} caps={caps}",unique.len());
    }
}
