mod big;
mod small_merge;

use palace::observation_open::packed::{pack, Codec, Mode, PackedTable};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
Usage: palace-tablebase [--out DIR] [--jobs N] [--smoke] [--raw-only]\n\
       palace-tablebase pack RAW PACKED\n\
\n\
Generate the two-player House clear-epoch table for 2–6 live cards and\n\
3/4 starting cards with an empty stock. Saves resumable checkpoints.\n\
  --out DIR    Output directory (default: target/palace-tablebase)\n\
  --jobs N     Number of concurrent workers (default: available CPUs)\n\
  --smoke      Small sample of every layer under DIR/smoke; not the full table\n\
  --raw-only   Skip the optional block-compressed output\n\
With the observer-zstd Cargo feature, also writes and verifies a Zstd table.\n\
The game does not automatically load the generated files.";

const FULL_COUNTS: [u32; 7] = [0, 0, 650, 19_380, 326_060, 4_187_398, 47_470_076];

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Generate {
        out: PathBuf,
        jobs: usize,
        smoke: bool,
        raw_only: bool,
    },
    Pack {
        raw: PathBuf,
        packed: PathBuf,
    },
}

fn parse(args: impl IntoIterator<Item = OsString>, default_jobs: usize) -> Result<Command> {
    let mut args = args.into_iter().peekable();
    if args.peek().is_some_and(|s| s == "pack") {
        args.next();
        let raw = args
            .next()
            .ok_or("pack requires RAW and PACKED paths")?
            .into();
        let packed = args
            .next()
            .ok_or("pack requires RAW and PACKED paths")?
            .into();
        if args.next().is_some() {
            return Err("pack takes exactly two paths".into());
        }
        return Ok(Command::Pack { raw, packed });
    }
    let mut out = PathBuf::from("target/palace-tablebase");
    let mut jobs = default_jobs;
    let (mut smoke, mut raw_only) = (false, false);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(Command::Help),
            Some("--out") => {
                let value = args.next().ok_or("--out requires a directory")?;
                if value.is_empty() || value.to_string_lossy().starts_with("--") {
                    return Err("--out requires a directory".into());
                }
                out = value.into();
            }
            Some("--jobs") => {
                jobs = args
                    .next()
                    .ok_or("--jobs requires a positive integer")?
                    .to_str()
                    .ok_or("invalid --jobs value")?
                    .parse()?;
                if jobs == 0 {
                    return Err("--jobs must be positive".into());
                }
            }
            Some("--smoke") => smoke = true,
            Some("--raw-only") => raw_only = true,
            _ => return Err(format!("unknown option: {:?}", arg).into()),
        }
    }
    Ok(Command::Generate {
        out,
        jobs,
        smoke,
        raw_only,
    })
}

fn lock_directory(dir: &Path) -> Result<File> {
    fs::create_dir_all(dir)?;
    let handle = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(dir.join(".palace-tablebase.lock"))?;
    handle
        .try_lock()
        .map_err(|e| format!("cannot lock {}: {e}", dir.display()))?;
    // The OS releases the lock on exit, including on an interrupt. Keep the
    // lock file itself so another process cannot acquire a different inode.
    Ok(handle)
}

fn pack_verified(raw: &Path, path: &Path) -> Result<()> {
    if !cfg!(feature = "observer-zstd") {
        return Err("compile with --features observer-zstd to write Zstd output".into());
    }
    if raw == path {
        return Err("RAW and PACKED paths must differ".into());
    }
    let source = fs::read(raw)?;
    if path.exists() {
        let bytes = fs::read(path)?;
        let table = PackedTable::open(&bytes)?;
        if table.mode() != Mode::Recommend || table.codec() != Codec::Zstd {
            return Err(
                "existing packed output has different settings; choose another path".into(),
            );
        }
        table.verify(&source, false)?;
        println!(
            "Verified existing packed table: {} rows, {} bytes ({})",
            table.rows(),
            bytes.len(),
            path.display()
        );
        return Ok(());
    }
    let (bytes, stats) = pack(&source, Mode::Recommend, Codec::Zstd, 1024)?;
    PackedTable::open(&bytes)?.verify(&source, false)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path.file_name().ok_or("missing output filename")?;
    let mut temp_name = OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".{}.tmp", std::process::id()));
    let temp = parent.join(temp_name);
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = (|| -> io::Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        // Link is atomic and refuses to replace an unexpected existing file.
        fs::hard_link(&temp, path)?;
        Ok(())
    })();
    let _ = fs::remove_file(&temp);
    result?;
    println!(
        "Verified {} rows; packed {} → {} bytes in {} blocks ({})",
        stats.rows,
        source.len(),
        bytes.len(),
        stats.blocks,
        path.display()
    );
    Ok(())
}

fn execute(cmd: Command) -> Result<()> {
    match cmd {
        Command::Help => println!("{HELP}"),
        Command::Pack { raw, packed } => {
            let parent = packed
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let _lock = lock_directory(parent)?;
            pack_verified(&raw, &packed)?;
        }
        Command::Generate {
            out,
            jobs,
            smoke,
            raw_only,
        } => {
            let out = if smoke { out.join("smoke") } else { out };
            let _lock = lock_directory(&out)?;
            println!(
                "Building Palace table with {jobs} worker(s){} in {}",
                if smoke { " (smoke sample)" } else { "" },
                out.display()
            );
            let layers = out.join("layers");
            fs::create_dir_all(&layers)?;
            let small = layers.join("closed-through-five.bin");
            small_merge::generate_small(
                &small,
                &layers.join("closed-through-five-checkpoints"),
                jobs,
                smoke,
            )
            .map_err(|e| e.to_string())?;
            let mut sources = big::generate(&layers, jobs, smoke)?;
            sources.push(small);
            let raw = out.join("palace-through-six-with-actions.bin");
            let stats = small_merge::merge_checked(&raw, &sources, (!smoke).then_some(FULL_COUNTS))
                .map_err(|e| e.to_string())?;
            if !smoke && stats.by_live != FULL_COUNTS {
                return Err(format!(
                    "incomplete table: expected {FULL_COUNTS:?}, got {:?}",
                    stats.by_live
                )
                .into());
            }
            println!(
                "Verified {} unique rows; {} identical duplicates; sizes 2–6: {:?}\nRaw: {}",
                stats.rows,
                stats.identical_duplicates,
                &stats.by_live[2..],
                raw.display()
            );
            if !raw_only && cfg!(feature = "observer-zstd") {
                pack_verified(&raw, &out.join("palace-through-six-with-actions.packed"))?;
            } else if !raw_only {
                println!("Tip: add Cargo feature observer-zstd for the packed table.");
            }
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    match parse(std::env::args_os().skip(1), cores).and_then(execute) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("palace-tablebase: {e}\nSee --help for usage.");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(s: &str) -> impl Iterator<Item = OsString> + '_ {
        s.split_whitespace().map(OsString::from)
    }
    #[test]
    fn defaults_to_available_cpus_and_uses_an_explicit_cap() {
        assert_eq!(
            parse(args(""), 16).unwrap(),
            Command::Generate {
                out: "target/palace-tablebase".into(),
                jobs: 16,
                smoke: false,
                raw_only: false,
            }
        );
        assert_eq!(
            parse(args("--out data --jobs 3 --smoke --raw-only"), 16).unwrap(),
            Command::Generate {
                out: "data".into(),
                jobs: 3,
                smoke: true,
                raw_only: true
            }
        );
        for invalid in [
            "--jobs 0",
            "--jobs",
            "--out --smoke",
            "--unknown",
            "pack only-one",
        ] {
            assert!(parse(args(invalid), 16).is_err(), "{invalid}");
        }
    }
    #[test]
    fn output_lock_is_released_without_removing_its_inode() {
        let root =
            std::env::temp_dir().join(format!("palace-tablebase-lock-test-{}", std::process::id()));
        let held = lock_directory(&root).unwrap();
        assert!(lock_directory(&root).is_err());
        drop(held);
        assert!(lock_directory(&root).is_ok());
        fs::remove_dir_all(&root).unwrap();
    }
}
