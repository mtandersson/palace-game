use palace::observation_open::{magic, validate_rows, ROW_LEN};
use palace::observation_table5::generate_rows;
use palace::RuleSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Row = [u8; ROW_LEN];
type Key = ([u8; 3], u64, [u8; 9]);

const HEADER: usize = 12;
const SHARD_MAGIC: &[u8; 8] = b"PSMOR001";
const SHARD_HEADER: usize = 8 + 8 + 4 + 8;
const SHARD_GROUPS: usize = 64;
const BATCH_ROWS: usize = 32_768;
const IO_BUFFER: usize = 256 * 1024;
static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MergeStats {
    pub rows: u32,
    pub identical_duplicates: u32,
    pub by_live: [u32; 7],
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

fn key(row: &Row) -> Key {
    let identity: [u8; 9] = row[..9].try_into().unwrap();
    (row[..3].try_into().unwrap(), hash(identity), identity)
}

fn rank_count(packed: u32) -> u32 {
    (u32::BITS - packed.leading_zeros()).div_ceil(4)
}

fn validate_batch(rules: RuleSet, body: &[u8]) -> io::Result<()> {
    if validate_rows(rules, body) == Some(body.len() / ROW_LEN) {
        Ok(())
    } else {
        Err(bad("row validation failed: malformed position, score, or action"))
    }
}

// Five-card V1 uses separate rank multisets for hand and known opponent
// cards. The joint format concatenates them and records their widths in
// the key's shape. Card ranks, scores, and hand-slot masks stay unchanged.
fn normalize(body: &[u8]) -> io::Result<Vec<Row>> {
    if !body.len().is_multiple_of(ROW_LEN) {
        return Err(bad("truncated five-card row"));
    }
    let mut rows = Vec::with_capacity(body.len() / ROW_LEN);
    for old in body.as_chunks::<ROW_LEN>().0 {
        let hand = u32::from(u16::from_le_bytes([old[3], old[4]]));
        let known = u32::from(u16::from_le_bytes([old[5], old[6]]));
        let shape = rank_count(hand) | (rank_count(known) << 3) | (u32::from(u16::from_le_bytes([old[7], old[8]])) << 12);
        let shown = hand | (known << (4 * rank_count(hand)));
        let mut row = [0; ROW_LEN];
        row[..3].copy_from_slice(&old[..3]);
        row[3..6].copy_from_slice(&shown.to_le_bytes()[..3]);
        row[6..9].copy_from_slice(&shape.to_le_bytes()[..3]);
        row[9..11].copy_from_slice(&old[9..11]);
        row[11] = match old[11] {
            16..=19 => old[11] + 16, // same blind slot in the joint encoding
            32 => 64,                // pass
            play_mask @ 1..=15 => play_mask,
            _ => return Err(bad("unknown five-card action")),
        };
        rows.push(row);
    }
    rows.sort_unstable_by_key(key);
    if !rows.windows(2).all(|pair| key(&pair[0]) < key(&pair[1])) {
        return Err(bad("duplicate normalized small-table key"));
    }
    Ok(rows)
}

// A checksummed checkpoint is still stale if the rules, observation
// adapter, evaluator, or layout changed. Bind its scope to the source files
// that define those semantics, not an absolute machine path or commit name.
fn scope_id(groups: &[u32]) -> u64 {
    let source_fingerprints = [
        include_bytes!("small_merge.rs").as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs")).as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/card.rs")).as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/bot.rs")).as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/counting.rs")).as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/repetition.rs")).as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/observation_table5.rs")).as_slice(),
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/observation_open.rs")).as_slice(),
    ];
    // Hash the immutable source inputs once, not once per shard.
    static EVALUATOR_FINGERPRINT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let fingerprint = EVALUATOR_FINGERPRINT.get_or_init(|| {
        hash(
            source_fingerprints
                .into_iter()
                .flat_map(|source| (source.len() as u64).to_le_bytes().into_iter().chain(source.iter().copied())),
        )
    });
    hash(fingerprint.to_le_bytes().into_iter().chain(groups.iter().flat_map(|group| group.to_le_bytes())))
}

// No partial output is opened under the destination filename. hard_link
// publishes the completed file without silently overwriting another run.
fn publish<T>(path: &Path, write: impl FnOnce(File) -> io::Result<T>) -> io::Result<T> {
    let mut name = path.file_name().ok_or_else(|| bad("output needs a filename"))?.to_os_string();
    name.push(format!(".{}.{}.tmp", std::process::id(), NEXT_TEMP.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(name);
    let file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = write(file).and_then(|value| {
        fs::hard_link(&tmp, path)?;
        Ok(value)
    });
    let _ = fs::remove_file(tmp);
    result
}

fn read_shard(path: &Path, groups: &[u32]) -> io::Result<Vec<u8>> {
    let bytes = fs::read(path)?;
    if bytes.get(..8) != Some(SHARD_MAGIC.as_slice()) || bytes.len() < SHARD_HEADER {
        return Err(bad(format!("invalid small checkpoint header: {}", path.display())));
    }
    let scope = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let rows = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let checksum = u64::from_le_bytes(bytes[20..28].try_into().unwrap());
    let body = &bytes[SHARD_HEADER..];
    if scope != scope_id(groups) || rows as usize != body.len() / ROW_LEN || checksum != hash(body.iter().copied()) {
        return Err(bad(format!("mismatched or damaged small checkpoint: {}", path.display())));
    }
    validate_batch(RuleSet::House, body)?;
    let mut prior = None;
    for raw in body.as_chunks::<ROW_LEN>().0 {
        let row: &Row = raw;
        let k = key(row);
        let rank_multiset = u32::from_le_bytes([k.0[0], k.0[1], k.0[2], 0]);
        if groups.binary_search_by_key(&k.0, |g| g.to_le_bytes()[..3].try_into().unwrap()).is_err()
            || prior.is_some_and(|p| p >= k)
            || !(2..=5).contains(&rank_count(rank_multiset))
        {
            return Err(bad(format!("checkpoint contains unordered or out-of-scope rows: {}", path.display())));
        }
        prior = Some(k);
    }
    Ok(bytes)
}

fn make_shard(path: &Path, groups: &[u32]) -> io::Result<()> {
    match read_shard(path, groups) {
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let (old, stats) = generate_rows(groups);
    let rows = normalize(&old)?;
    if rows.len() != stats.keys {
        return Err(bad("generated small shard count mismatch"));
    }
    let body: Vec<_> = rows.into_iter().flatten().collect();
    validate_batch(RuleSet::House, &body)?;
    let row_count = u32::try_from(stats.keys).map_err(|_| bad("small shard row count overflow"))?;
    publish(path, |mut out| {
        out.write_all(SHARD_MAGIC)?;
        out.write_all(&scope_id(groups).to_le_bytes())?;
        out.write_all(&row_count.to_le_bytes())?;
        out.write_all(&hash(body.iter().copied()).to_le_bytes())?;
        out.write_all(&body)?;
        out.sync_all()
    })
}

fn generate_groups(out: &Path, checkpoints: &Path, workers: usize, groups: &[u32]) -> io::Result<u32> {
    if workers == 0 || groups.is_empty() {
        return Err(bad("small-table generation requires workers and rank groups"));
    }
    fs::create_dir_all(checkpoints)?;
    let shards: Vec<_> = groups.chunks(SHARD_GROUPS).collect();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let shard_path = |i| checkpoints.join(format!("small-{i:04}.psm"));
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers.min(shards.len()))
            .map(|_| {
                scope.spawn(|| loop {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(groups) = shards.get(i) else {
                        return Ok(());
                    };
                    if let Err(e) = make_shard(&shard_path(i), groups) {
                        stop.store(true, Ordering::Relaxed);
                        return Err(e);
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if n.is_multiple_of(16) || n == shards.len() {
                        eprintln!("Closed 2–5: {n}/{} checkpoints ready", shards.len());
                    }
                })
            })
            .collect();
        let mut result = Ok(());
        for thread in threads {
            match thread.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => result = Err(e),
                Err(_) => {
                    stop.store(true, Ordering::Relaxed);
                    result = Err(bad("small-table generator worker panicked"));
                }
            }
        }
        result
    })?;
    write_or_verify(RuleSet::House, out, |file| {
        let mut total = 0u32;
        let mut last_key = None;
        for (i, groups) in shards.iter().enumerate() {
            let bytes = read_shard(&shard_path(i), groups)?;
            let n = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
            let body = &bytes[SHARD_HEADER..];
            if let Some(first) = body.get(..ROW_LEN) {
                let k = key(first.try_into().unwrap());
                if last_key.is_some_and(|old| old >= k) {
                    return Err(bad("small-table shards overlap or are out of order"));
                }
                last_key = Some(key(body[body.len() - ROW_LEN..].try_into().unwrap()));
            }
            total = total.checked_add(n).ok_or_else(|| bad("small-table count overflow"))?;
            file.body(body)?;
        }
        Ok((total, total))
    })
}

/// Generate and verify all closed 2–5-card rows, reusing valid checkpoints.
/// Smoke mode still evaluates all four card counts; it is not a full table.
pub fn generate_small(out: &Path, checkpoints: &Path, workers: usize, smoke: bool) -> Result<(), Error> {
    let mut groups = palace::observation_table5::rank_groups(5);
    if smoke {
        groups = groups.into_iter().step_by(97).collect();
    }
    let directory = checkpoints.join(if smoke { "small-v1-smoke" } else { "small-v1" });
    let rows = generate_groups(out, &directory, workers, &groups)?;
    eprintln!("Closed 2–5: {rows} canonical rows written");
    Ok(())
}

fn open_raw(rules: RuleSet, path: &Path) -> io::Result<(BufReader<File>, u32)> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(IO_BUFFER, file);
    let mut h = [0; HEADER];
    reader.read_exact(&mut h)?;
    let rows = u32::from_le_bytes(h[8..].try_into().unwrap());
    if h[..8] != magic(rules) || len != HEADER as u64 + ROW_LEN as u64 * u64::from(rows) {
        return Err(bad(format!("invalid table header or count: {}", path.display())));
    }
    Ok((reader, rows))
}

enum TableSink {
    New(BufWriter<File>),
    Existing { reader: BufReader<File>, rows: u32 },
}

impl TableSink {
    fn body(&mut self, data: &[u8]) -> io::Result<()> {
        match self {
            Self::New(out) => out.write_all(data),
            Self::Existing { reader, .. } => {
                let mut scratch = [0; 8192];
                for chunk in data.chunks(scratch.len()) {
                    reader.read_exact(&mut scratch[..chunk.len()])?;
                    if scratch[..chunk.len()] != *chunk {
                        return Err(bad("existing output differs from merged sources"));
                    }
                }
                Ok(())
            }
        }
    }

    fn finish(&mut self, n: u32) -> io::Result<()> {
        match self {
            Self::New(out) => {
                out.seek(SeekFrom::Start(8))?;
                out.write_all(&n.to_le_bytes())?;
                out.flush()?;
                out.get_ref().sync_all()?;
                if out.get_ref().metadata()?.len() != HEADER as u64 + ROW_LEN as u64 * u64::from(n) {
                    return Err(bad("assembled row count and length disagree"));
                }
            }
            Self::Existing { reader, rows } => {
                if *rows != n || reader.read(&mut [0])? != 0 {
                    return Err(bad("existing output has a different row count"));
                }
            }
        }
        Ok(())
    }
}

fn write_or_verify<T>(rules: RuleSet, path: &Path, assemble: impl FnOnce(&mut TableSink) -> io::Result<(u32, T)>) -> io::Result<T> {
    match open_raw(rules, path) {
        Ok((reader, rows)) => {
            let mut out = TableSink::Existing { reader, rows };
            let (n, stats) = assemble(&mut out)?;
            out.finish(n)?;
            Ok(stats)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => publish(path, |file| {
            let mut file = BufWriter::with_capacity(IO_BUFFER, file);
            file.write_all(&magic(rules))?;
            file.write_all(&0u32.to_le_bytes())?;
            let mut out = TableSink::New(file);
            let (n, stats) = assemble(&mut out)?;
            out.finish(n)?;
            Ok(stats)
        }),
        Err(e) => Err(e),
    }
}

struct Input {
    path: PathBuf,
    reader: BufReader<File>,
    remaining: u32,
    prior: Option<Key>,
    peek: Option<(Key, Row)>,
}

impl Input {
    fn open(rules: RuleSet, path: &Path) -> io::Result<Self> {
        let (reader, remaining) = open_raw(rules, path)?;
        let mut input = Self { path: path.into(), reader, remaining, prior: None, peek: None };
        input.step()?;
        Ok(input)
    }

    fn step(&mut self) -> io::Result<()> {
        if self.remaining == 0 {
            self.peek = None;
            return Ok(());
        }
        let mut row = [0; ROW_LEN];
        self.reader.read_exact(&mut row)?;
        let k = key(&row);
        if self.prior.is_some_and(|prior| prior >= k) {
            return Err(bad(format!("input table is not strictly ordered: {}", self.path.display())));
        }
        self.remaining -= 1;
        self.prior = Some(k);
        self.peek = Some((k, row));
        Ok(())
    }
}

/// Merge canonical tables for one rule set using bounded memory. Equal keys can
/// overlap only if both score and move match byte for byte.
pub fn merge_checked(rules: RuleSet, out: &Path, files: &[PathBuf], expected: Option<[u32; 7]>) -> Result<MergeStats, Error> {
    if files.is_empty() {
        return Err(bad("at least one table is required").into());
    }
    let mut inputs = files.iter().map(|p| Input::open(rules, p)).collect::<io::Result<Vec<_>>>()?;
    let stats = write_or_verify(rules, out, |out| {
        let mut result = MergeStats::default();
        let mut previous = None;
        let mut batch = Vec::with_capacity(ROW_LEN * BATCH_ROWS);
        while let Some((i, (k, row))) =
            inputs.iter().enumerate().filter_map(|(i, f)| f.peek.map(|peek| (i, peek))).min_by_key(|(_, (k, _))| *k)
        {
            inputs[i].step()?;
            if let Some((older, value)) = previous {
                if k == older {
                    if row != value {
                        return Err(bad("same position has conflicting score or action"));
                    }
                    result.identical_duplicates =
                        result.identical_duplicates.checked_add(1).ok_or_else(|| bad("duplicate count overflow"))?;
                    continue;
                }
            }
            previous = Some((k, row));
            let live = u32::from_le_bytes([k.0[0], k.0[1], k.0[2], 0]);
            let size = rank_count(live) as usize;
            if !(2..=6).contains(&size) {
                return Err(bad("position has an invalid number of live cards"));
            }
            result.rows = result.rows.checked_add(1).ok_or_else(|| bad("row count overflow"))?;
            result.by_live[size] += 1;
            batch.extend_from_slice(&row);
            if batch.len() == ROW_LEN * BATCH_ROWS {
                validate_batch(rules, &batch)?;
                out.body(&batch)?;
                batch.clear();
            }
        }
        validate_batch(rules, &batch)?;
        out.body(&batch)?;
        if let Some(expected) = expected {
            if result.by_live != expected {
                return Err(bad(format!("incomplete table: expected {expected:?}, got {:?}", result.by_live)));
            }
        }
        Ok((result.rows, result))
    })?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use palace::observation_table5::rank_groups;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let tmp = std::env::temp_dir().join(format!(
                "palace-small-merge-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&tmp).unwrap();
            Self(tmp)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn standard_rows_open_only_as_a_standard_table() {
        use palace::observation_open::{self as model, packed};
        let (body, stats) = model::generate_layer(RuleSet::Standard, &model::rank_groups(RuleSet::Standard, 2), 3, false);
        assert_eq!(stats.keys, 689);
        let mut raw = magic(RuleSet::Standard).to_vec();
        raw.extend(689_u32.to_le_bytes());
        raw.extend(body);
        assert!(model::Table::open(raw.clone()).is_some());
        let (packed, _) = packed::pack(&raw, packed::Mode::Recommend, packed::Codec::Plain, 1024).unwrap();
        let table = packed::PackedTable::open(&packed).unwrap();
        assert_eq!(table.rules(), RuleSet::Standard);
        assert!(table.verify(&raw, true).unwrap() >= 689);
        // The same rows with the House signature include positions which
        // cannot occur under House rules.
        raw[..8].copy_from_slice(&magic(RuleSet::House));
        assert!(model::Table::open(raw.clone()).is_none());
        assert!(table.verify(&raw, false).is_err());
    }

    #[test]
    fn small_checkpoints_resume_deterministically_and_merge_deduplicates() {
        let root = Scratch::new();
        let (one, two, joint) = (root.0.join("one"), root.0.join("two"), root.0.join("joint"));
        let ck = root.0.join("ck");
        let g = rank_groups(2);
        assert_eq!(generate_groups(&one, &ck, 3, &g).unwrap(), 650);
        assert_eq!(generate_groups(&two, &ck, 1, &g).unwrap(), 650);
        let parity = MergeStats { rows: 650, identical_duplicates: 650, by_live: [0, 0, 650, 0, 0, 0, 0] };
        assert_eq!(merge_checked(RuleSet::House, &joint, &[one.clone(), two.clone()], Some(parity.by_live)).unwrap(), parity);
        assert_eq!(fs::read(&one).unwrap(), fs::read(&joint).unwrap());
        // Both existing layer files and the existing output are checked
        // without clobbering them, including when a resume changes workers.
        assert_eq!(generate_groups(&one, &ck, 2, &g).unwrap(), 650);
        assert_eq!(merge_checked(RuleSet::House, &joint, &[one.clone(), two.clone()], Some(parity.by_live)).unwrap(), parity);
        let wrong_count = root.0.join("wrong-count");
        assert!(merge_checked(RuleSet::House, &wrong_count, std::slice::from_ref(&one), Some([0; 7])).is_err());
        assert!(!wrong_count.exists());
        let mut modified = fs::read(&two).unwrap();
        let score = &mut modified[HEADER + 9..HEADER + 11];
        let old = u16::from_le_bytes(score.try_into().unwrap());
        score.copy_from_slice(&(if old == 0 { 1u16 } else { 0u16 }).to_le_bytes());
        fs::write(&two, modified).unwrap();
        let rejected = root.0.join("rejected");
        assert!(merge_checked(RuleSet::House, &rejected, &[one, two], None).unwrap_err().to_string().contains("conflicting"));
        assert!(!rejected.exists());
    }
}
