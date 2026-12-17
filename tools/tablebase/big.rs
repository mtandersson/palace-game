use palace::observation_open::{
    generate_layer, rank_groups, validate_layer_rows, Stats, MAGIC, ROW_LEN,
};
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SHARD_MAGIC: &[u8; 8] = b"POBGB001";
const FIELDS: usize = 12;
const HEADER: usize = 8 + 8 + FIELDS * 8 + 8;
const GROUPS_PER_SHARD: usize = 64;
const SMOKE_GROUPS: usize = 17;
const SMOKE_GROUPS_PER_SHARD: usize = 8;

#[derive(Clone, Copy)]
struct Layer {
    id: &'static str,
    live: usize,
    starting: usize,
    open: bool,
    rows: usize,
}
const LAYERS: [Layer; 4] = [
    Layer {
        id: "five-start3-open",
        live: 5,
        starting: 3,
        open: true,
        rows: 224_405,
    },
    Layer {
        id: "six-start3-open",
        live: 6,
        starting: 3,
        open: true,
        rows: 8_540_475,
    },
    Layer {
        id: "six-start4-open",
        live: 6,
        starting: 4,
        open: true,
        rows: 854_183,
    },
    Layer {
        id: "six-start34-closed",
        live: 6,
        starting: 4,
        open: false,
        rows: 38_075_418,
    },
];

fn hash(parts: &[&[u8]]) -> u64 {
    parts
        .iter()
        .flat_map(|p| p.iter())
        .fold(0xcbf29ce484222325, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
}

fn fingerprint() -> u64 {
    // Bind checkpoint reuse to evaluator sources rather than wall clock, a
    // checkout path, optimization options, or the requested worker count.
    // These are all modules used by the game/observation model, conservatively.
    macro_rules! source {
        ($name:literal) => {
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/", $name))
        };
    }
    hash(&[
        include_bytes!("big.rs"),
        source!("lib.rs"),
        source!("card.rs"),
        source!("counting.rs"),
        source!("repetition.rs"),
        source!("bot.rs"),
        source!("observation_open.rs"),
    ])
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn io_other(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(err.to_string())
}

fn shard_id(fingerprint: u64, layer: Layer, idx: usize, groups: &[u32]) -> u64 {
    let groups = groups
        .iter()
        .flat_map(|g| g.to_le_bytes())
        .collect::<Vec<_>>();
    hash(&[
        &fingerprint.to_le_bytes(),
        layer.id.as_bytes(),
        &(idx as u64).to_le_bytes(),
        &groups,
    ])
}

fn decode<'a>(
    layer: Layer,
    id: u64,
    groups: &[u32],
    bytes: &'a [u8],
) -> io::Result<([usize; FIELDS], &'a [u8])> {
    let bad = || invalid("shard header, checksum, ordering, or row domain does not match");
    if bytes.len() < HEADER || &bytes[..8] != SHARD_MAGIC {
        return Err(bad());
    }
    let body = &bytes[HEADER..];
    let num = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    if id != num(8) || hash(&[&bytes[..HEADER - 8], body]) != num(HEADER - 8) {
        return Err(bad());
    }
    let mut fields = [0; FIELDS];
    for (i, dst) in fields.iter_mut().enumerate() {
        *dst = usize::try_from(num(16 + i * 8)).map_err(|_| bad())?;
    }
    if fields[0].checked_mul(ROW_LEN) != Some(body.len())
        || fields[7..11]
            .iter()
            .copied()
            .try_fold(0usize, usize::checked_add)
            != Some(fields[0])
        || fields[4] != if layer.open { fields[0] } else { 0 }
        || fields[5] > fields[0]
        || fields[6] > fields[4]
        || fields[6] > fields[5]
        || fields[11] > fields[0]
        || validate_layer_rows(body, groups, layer.live, layer.starting, layer.open)
            != Some(fields[0])
    {
        return Err(bad());
    }
    Ok((fields, body))
}

fn checkpoint_bytes(id: u64, stats: &Stats, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER + body.len());
    bytes.extend(SHARD_MAGIC);
    bytes.extend(id.to_le_bytes());
    for x in stats.boundary_fields() {
        bytes.extend((x as u64).to_le_bytes());
    }
    bytes.extend(hash(&[&bytes, body]).to_le_bytes());
    bytes.extend(body);
    bytes
}

/// Crash-safe publication; a leftover temp file is never treated as complete.
fn publish(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    let mut file = BufWriter::new(File::create(&temp)?);
    write(&mut file)?;
    file.flush()?;
    file.get_ref().sync_all()?;
    drop(file);
    fs::rename(&temp, path)?;
    File::open(path.parent().expect("generator paths have parents"))?.sync_all()
}

struct Shard<'a> {
    id: u64,
    groups: &'a [u32],
    path: PathBuf,
}
impl Shard<'_> {
    fn decode<'a>(&self, layer: Layer, bytes: &'a [u8]) -> io::Result<([usize; FIELDS], &'a [u8])> {
        decode(layer, self.id, self.groups, bytes).map_err(|err| {
            invalid(format!(
                "{}: {err}; move the invalid shard aside to regenerate it",
                self.path.display(),
            ))
        })
    }

    fn generate(&self, layer: Layer) -> io::Result<usize> {
        let began = Instant::now();
        let (body, stats) = generate_layer(self.groups, layer.starting, layer.open);
        let bytes = checkpoint_bytes(self.id, &stats, &body);
        self.decode(layer, &bytes)?;
        publish(&self.path, |file| file.write_all(&bytes))?;
        eprintln!(
            "{} {}: {} rows ({:.1?})",
            layer.id,
            self.path.file_stem().unwrap_or_default().to_string_lossy(),
            stats.keys,
            began.elapsed(),
        );
        Ok(stats.keys)
    }
}

fn workers(layer: Layer, shards: &[&Shard<'_>], jobs: usize) -> io::Result<()> {
    let next = AtomicUsize::new(0);
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..jobs.min(shards.len()))
            .map(|_| {
                scope.spawn(|| {
                    while !cancel.load(Ordering::Relaxed) {
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        let Some(shard) = shards.get(idx) else {
                            break;
                        };
                        if let Err(err) = shard.generate(layer) {
                            cancel.store(true, Ordering::Relaxed);
                            return Err(err);
                        }
                    }
                    Ok(())
                })
            })
            .collect();
        let mut result = Ok(());
        for handle in handles {
            let item = handle
                .join()
                .unwrap_or_else(|_| Err(io_other("table generator worker panicked")));
            if result.is_ok() {
                result = item;
            }
        }
        result
    })
}

fn validate_complete(
    path: &Path,
    header: &[u8],
    layer: Layer,
    shards: &[Shard<'_>],
) -> io::Result<()> {
    let mut input = BufReader::new(File::open(path)?);
    let mut buf = vec![0; header.len()];
    let mismatch = || {
        invalid(format!(
            "{} differs from verified shards; move it aside to reassemble",
            path.display()
        ))
    };
    input.read_exact(&mut buf)?;
    if buf != header {
        return Err(mismatch());
    }
    for shard in shards {
        let bytes = fs::read(&shard.path)?;
        let (_, expected) = shard.decode(layer, &bytes)?;
        buf.resize(expected.len(), 0);
        input.read_exact(&mut buf)?;
        if buf != expected {
            return Err(mismatch());
        }
    }
    let mut extra = [0];
    if input.read(&mut extra)? != 0 {
        return Err(mismatch());
    }
    Ok(())
}

fn generate_one(
    out: &Path,
    layer: Layer,
    fingerprint: u64,
    jobs: usize,
    smoke: bool,
) -> Result<PathBuf> {
    // Normal operation uses all groups of exactly that live size; different
    // lengths never leak into a layer. Smoke takes exactly the same 17 evenly
    // spaced groups used by the archived open-reserve cross-checks.
    let all: Vec<_> = rank_groups(layer.live)
        .into_iter()
        .filter(|&v| v >= 1 << (4 * (layer.live - 1)))
        .collect();
    let groups = if smoke {
        (0..SMOKE_GROUPS)
            .map(|i| all[(i * all.len() + all.len() / 2) / SMOKE_GROUPS])
            .collect()
    } else {
        all
    };
    let folder = out.join(".big-checkpoints").join(layer.id);
    fs::create_dir_all(&folder)?;
    let manifest = folder.join("model");
    let binding = format!("POBGB001 {fingerprint:016x} {} smoke={smoke}\n", layer.id);
    match fs::read_to_string(&manifest) {
        Ok(previous) if previous == binding => {}
        Ok(_) => {
            return Err(invalid(format!(
                "{} belongs to another generator model; use a different output directory",
                folder.display(),
            ))
            .into())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            for entry in fs::read_dir(&folder)? {
                if entry?.path().extension().is_some_and(|ext| ext == "pors") {
                    return Err(invalid(
                        "unbound checkpoint directory; use a different output directory",
                    )
                    .into());
                }
            }
            publish(&manifest, |f| f.write_all(binding.as_bytes()))?;
        }
        Err(err) => return Err(err.into()),
    }

    let chunk_size = if smoke {
        SMOKE_GROUPS_PER_SHARD
    } else {
        GROUPS_PER_SHARD
    };
    let shards: Vec<_> = groups
        .chunks(chunk_size)
        .enumerate()
        .map(|(i, groups)| Shard {
            id: shard_id(fingerprint, layer, i, groups),
            groups,
            path: folder.join(format!("part-{i:04}.pors")),
        })
        .collect();
    let mut missing = Vec::new();
    for shard in &shards {
        match fs::read(&shard.path) {
            Ok(bytes) => {
                shard.decode(layer, &bytes)?;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => missing.push(shard),
            Err(err) => return Err(err.into()),
        }
    }
    let output = out.join(format!("{}.bin", layer.id));
    if output.exists() && !missing.is_empty() {
        return Err(invalid(format!(
            "{} exists without all checkpoints; use a new output directory or move the file aside",
            output.display(),
        ))
        .into());
    }
    eprintln!(
        "{}: {} groups, {}/{} checkpoints reused, {} workers",
        layer.id,
        groups.len(),
        shards.len() - missing.len(),
        shards.len(),
        jobs.min(missing.len()),
    );
    workers(layer, &missing, jobs)?;

    let mut totals = Stats::default();
    for shard in &shards {
        let bytes = fs::read(&shard.path)?;
        let (fields, _) = shard.decode(layer, &bytes)?;
        totals.add_boundary_fields(fields);
    }
    if totals.keys == 0 || !smoke && totals.keys != layer.rows {
        return Err(invalid(format!(
            "{} unexpected total: {} rows",
            layer.id, totals.keys
        ))
        .into());
    }
    let mut header = MAGIC.to_vec();
    header.extend(u32::try_from(totals.keys)?.to_le_bytes());
    if output.exists() {
        validate_complete(&output, &header, layer, &shards)?;
    } else {
        publish(&output, |writer| {
            writer.write_all(&header)?;
            for shard in &shards {
                let bytes = fs::read(&shard.path)?;
                let (_, body) = shard.decode(layer, &bytes)?;
                writer.write_all(body)?;
            }
            Ok(())
        })?;
    }
    eprintln!(
        "{}: {} rows, {} bytes",
        layer.id,
        totals.keys,
        output.metadata()?.len()
    );
    Ok(output)
}

/// Generate the five-card open-reserve and three distinct six-card layers.
/// Checkpoints and tables stay below `out` (or its `big-smoke` subdirectory).
/// A changed evaluator or a damaged checkpoint fails closed; rerun identical
/// code after interruption and the verified parts will be reused.
pub fn generate(out: &Path, jobs: usize, smoke: bool) -> Result<Vec<PathBuf>> {
    if jobs == 0 {
        return Err(invalid("--jobs must be positive").into());
    }
    let out = if smoke {
        out.join("big-smoke")
    } else {
        out.to_path_buf()
    };
    fs::create_dir_all(&out)?;
    let guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(out.join(".big-generator.lock"))?;
    guard
        .try_lock()
        .map_err(|err| io_other(format!("cannot lock {}: {err}", out.display())))?;
    let fingerprint = fingerprint();
    let result = LAYERS
        .into_iter()
        .map(|layer| generate_one(&out, layer, fingerprint, jobs, smoke))
        .collect();
    drop(guard);
    result
}
