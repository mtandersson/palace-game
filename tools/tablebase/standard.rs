//! Generate Standard one live count at a time. The prior layer is available
//! to every worker only after merging, count validation and full row readback.
use super::{fs, io, lock_directory, Command, OpenOptions, OsString, Path, Result, Write};
use palace::standard_open::{self, table as model};
#[allow(dead_code)]
#[path = "big.rs"]
mod big;
#[allow(dead_code)]
#[path = "small_merge.rs"]
mod small_merge;
include!("pack.rs");

const CLOSED: [usize; 7] = [0, 0, 689, 19682, 327509, 3902262, 36491663];
const OPEN: [usize; 7] = [0, 0, 0, 0, 0, 224705, 8543145];

pub(super) fn execute(cmd: Command) -> Result<()> {
    let Command::Generate { out, jobs, smoke, raw_only } = cmd else {
        return match cmd {
            Command::Pack { raw, packed } => pack_verified(&raw, &packed),
            _ => super::execute(cmd),
        };
    };
    let out = out.join("standard");
    let out = if smoke { out.join("smoke") } else { out };
    let _lock = lock_directory(&out)?;
    println!("Standard, {jobs} workers. One live card is terminal.");
    let mut files = Vec::new();
    let mut counts = [0; 7];
    for live in 2..=6 {
        let mut sources = Vec::new();
        for (open, rows, id) in [
            (false, CLOSED[live], ["", "", "two", "three", "four", "five", "six"][live]),
            (true, OPEN[live], if live == 5 { "five-open" } else { "six-open" }),
        ] {
            if rows > 0 {
                let layer = big::Layer { id, live, starting: 3, open, rows };
                sources.push(big::generate_one(&out, layer, big::fingerprint(), jobs, smoke)?);
            }
        }
        let file = out.join(format!("live-{live}.bin"));
        counts[live] = (CLOSED[live] + OPEN[live]) as u32;
        let mut expected = [0; 7];
        expected[live] = counts[live];
        let stats = small_merge::merge_checked(&file, &sources, (!smoke).then_some(expected)).map_err(|e| e.to_string())?;
        let hits = standard_open::HITS.swap(0, std::sync::atomic::Ordering::Relaxed);
        println!("Verified {live} live cards, {} rows, {hits} prior layer hits during computation", stats.rows);
        if live < 6 {
            standard_open::install(live, model::Table::open(fs::read(&file)?).ok_or("invalid Standard layer")?);
        }
        files.push(file);
    }
    let raw = out.join("standard-through-six.bin");
    let stats = small_merge::merge_checked(&raw, &files, (!smoke).then_some(counts)).map_err(|e| e.to_string())?;
    println!("Verified Standard: {} rows {:?}", stats.rows, stats.by_live);
    if !raw_only && cfg!(feature = "observer-zstd") {
        pack_verified(&raw, &out.join("standard-through-six.packed"))?;
    }
    Ok(())
}
