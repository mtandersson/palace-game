//! Block-packed endgame tables.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
#[path = "browser.rs"]
pub(crate) mod browser;
use super::{action_id, digits, magic, rules_of, validate_rows, ObsKey, KEY_LEN, POINT, ROW_LEN};
use crate::bot::{Action, Observation};
use crate::RuleSet;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

const PACK_MAGIC: &[u8; 8] = b"POVPK001";
const HDR: usize = 36;
const INDEX: usize = 33;
const RECORD: usize = 10;
const MAX_ROWS: usize = 2048;
const MAX_SCORES: usize = 1024;
type Key = [u8; KEY_LEN];

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Mode {
    ScoreOnly,
    Recommend,
}
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Codec {
    Plain,
    Zstd,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Format(&'static str),
    Integrity,
    Actions,
    Compression,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "observer pack: {self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Value {
    pub points: u16,
    pub action_id: Option<u8>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recommendation {
    pub points: u16,
    pub action: Option<Action>,
}
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub rows: usize,
    pub blocks: usize,
    pub key_bytes: usize,
    pub dictionary_bytes: usize,
    pub raw_block_bytes: usize,
    pub stored_block_bytes: usize,
    pub max_scores: usize,
}
#[derive(Clone)]
struct SourceRow {
    key: Key,
    points: u16,
    action: u8,
}
#[derive(Clone)]
struct Frame {
    first: Key,
    offset: usize,
    stored: usize,
    raw: usize,
    rows: usize,
    crc: u32,
}
pub struct PackedTable<'a> {
    bytes: &'a [u8],
    index: PackedIndex,
}

fn short(s: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(s.get(at..at + 2).ok_or(Error::Format("short u16"))?.try_into().unwrap()))
}
fn wide(s: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(s.get(at..at + 4).ok_or(Error::Format("short u32"))?.try_into().unwrap()))
}
fn ext(s: &[u8], at: usize) -> Result<usize, Error> {
    let v = u64::from_le_bytes(s.get(at..at + 8).ok_or(Error::Format("short u64"))?.try_into().unwrap());
    usize::try_from(v).map_err(|_| Error::Format("offset does not fit host"))
}
const fn crc_lut() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut x = i as u32;
        let mut j = 0;
        while j < 8 {
            x = (x >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(x & 1)));
            j += 1;
        }
        t[i] = x;
        i += 1;
    }
    t
}
const CRC: [u32; 256] = crc_lut();
fn crc(parts: &[&[u8]]) -> u32 {
    let mut x = !0u32;
    for b in parts.iter().flat_map(|p| p.iter()) {
        x = (x >> 8) ^ CRC[(x as u8 ^ *b) as usize];
    }
    !x
}
fn add(a: usize, b: usize) -> Result<usize, Error> {
    a.checked_add(b).ok_or(Error::Format("length overflow"))
}

fn unpack_key(row: &[u8]) -> Result<Key, Error> {
    let mut key: Key = row.get(..KEY_LEN).ok_or(Error::Format("short record"))?.try_into().unwrap();
    // Live ranks are non-zero nibbles, with zeros used only as fixed-width padding.
    let live = key[..3].iter().map(|b| usize::from(b & 15 != 0) + usize::from(b >> 4 != 0)).sum::<usize>();
    key[8] &= 3;
    let shape = u32::from_le_bytes([key[6], key[7], key[8], 0]);
    let known = (0..6).map(|i| ((shape >> (3 * i)) & 7) as usize).sum::<usize>();
    let u = live.checked_sub(known).filter(|n| *n <= 5).ok_or(Error::Format("invalid derived count"))?;
    key[8] |= (u as u8) << 2;
    Ok(key)
}
fn packed_row(key: Key, score: usize, ordinal: usize) -> Result<[u8; RECORD], Error> {
    if score >= MAX_SCORES {
        return Err(Error::Format("too many exact scores"));
    }
    if ordinal >= 16 {
        return Err(Error::Actions);
    }
    let mut row = [0u8; RECORD];
    row[..KEY_LEN].copy_from_slice(&key);
    row[8] = (key[8] & 3) | ((score as u8 & 63) << 2);
    row[9] = ((score >> 6) as u8 & 15) | ((ordinal as u8) << 4);
    if unpack_key(&row)? != key {
        return Err(Error::Format("noncanonical unknown count"));
    }
    Ok(row)
}

fn pack_menu(mask_ids: &mut Vec<u8>) -> Result<(), Error> {
    mask_ids.sort_unstable();
    mask_ids.dedup();
    if mask_ids.is_empty() || mask_ids.len() > 16 {
        return Err(Error::Actions);
    }
    Ok(())
}
/// Exact rank-only root menu for a certified empty-stock, empty-pile clear.
/// Open slots are ordered; hand slots are already rank/slot canonicalized.
/// Independent live verification uses the game engine's typed legal menu.
fn root_ids(k: ObsKey) -> Result<Vec<u8>, Error> {
    if !k.structurally_valid() {
        return Err(Error::Format("invalid key"));
    }
    let [h, known, a, _, x, _, _] = k.sizes();
    if h + a == 0 {
        return Ok((0..x).map(|i| super::BLIND + i as u8).collect());
    }
    let v = digits(super::low24(&k.bytes[3..6]));
    let own = if h != 0 { &v[..h] } else { &v[h + known..h + known + a] };
    let finish = |rank: u8, count: usize| k.rules == RuleSet::Standard || h + a + x > count || !matches!(rank, 2 | 10 | 14);
    let mut same = [0u8; 15];
    let mut first = [0u8; 15];
    for (i, &r) in own.iter().enumerate() {
        let rank = u8::from(r) as usize;
        same[rank] |= 1 << i;
        if first[rank] == 0 {
            first[rank] = 1 << i;
        }
    }
    let mut ids = Vec::new();
    for r in 2u8..=14 {
        let s = same[r as usize];
        let mut m = s;
        while m > 0 {
            if finish(r, m.count_ones() as usize) {
                ids.push(m);
            }
            m = (m - 1) & s;
        }
        if k.rules == RuleSet::Standard {
            continue;
        }
        let mut mask = 0u8;
        for high in r..=14 {
            let at = first[high as usize];
            if high == 10 || at == 0 {
                break;
            }
            mask |= at;
            if high - r >= 2 && finish(high, (high - r + 1) as usize) {
                ids.push(mask);
            }
        }
    }
    if ids.is_empty() {
        ids.push(super::PASS);
    }
    pack_menu(&mut ids)?;
    Ok(ids)
}
fn value_for(row: &[u8], scores: &[u8], ids: &[u8], mode: Mode) -> Result<Value, Error> {
    let score = usize::from(row[8] >> 2) | (usize::from(row[9] & 15) << 6);
    let ordinal = usize::from(row[9] >> 4);
    let points = short(scores, 2 * score)?;
    if points > 2 * POINT {
        return Err(Error::Format("value out of range"));
    }
    let action_id = match mode {
        Mode::ScoreOnly if ordinal == 0 => None,
        Mode::ScoreOnly => return Err(Error::Format("score-only uses zero ordinal")),
        Mode::Recommend => Some(*ids.get(ordinal).ok_or(Error::Actions)?),
    };
    Ok(Value { points, action_id })
}
fn source_rows(raw: &[u8]) -> Result<(RuleSet, Vec<SourceRow>), Error> {
    let rules = raw.get(..8).and_then(rules_of).ok_or(Error::Format("expected POVOR001 or POSTD001 source"))?;
    let n = wide(raw, 8)? as usize;
    let data = raw.get(12..).ok_or(Error::Format("source header"))?;
    if validate_rows(rules, data) != Some(n) || n == 0 {
        return Err(Error::Format("source rows"));
    }
    let mut out: Vec<_> = data
        .as_chunks::<ROW_LEN>()
        .0
        .iter()
        .map(|r| SourceRow { key: r[..KEY_LEN].try_into().unwrap(), points: u16::from_le_bytes([r[9], r[10]]), action: r[11] })
        .collect();
    out.sort_unstable_by_key(|r| r.key);
    Ok((rules, out))
}

fn encode(codec: Codec, raw: &[u8]) -> Result<Vec<u8>, Error> {
    match codec {
        Codec::Plain => Ok(raw.to_vec()),
        #[cfg(feature = "zstd")]
        Codec::Zstd => zstd::bulk::compress(raw, 3).map_err(|_| Error::Compression),
        #[cfg(not(feature = "zstd"))]
        Codec::Zstd => Err(Error::Compression),
    }
}

fn decode(codec: Codec, bytes: &[u8], size: usize) -> Result<Cow<'_, [u8]>, Error> {
    match codec {
        Codec::Plain if bytes.len() == size => Ok(Cow::Borrowed(bytes)),
        Codec::Plain => Err(Error::Format("plain frame size")),
        #[cfg(all(not(feature = "zstd"), feature = "web", target_arch = "wasm32"))]
        Codec::Zstd => {
            use std::io::Read;
            let decoder = ruzstd::decoding::StreamingDecoder::new(bytes).map_err(|_| Error::Compression)?;
            let mut raw = Vec::with_capacity(size);
            decoder.take(size as u64 + 1).read_to_end(&mut raw).map_err(|_| Error::Compression)?;
            if raw.len() != size {
                return Err(Error::Compression);
            }
            Ok(Cow::Owned(raw))
        }
        #[cfg(not(any(feature = "zstd", all(feature = "web", target_arch = "wasm32"))))]
        Codec::Zstd => Err(Error::Compression),
        #[cfg(feature = "zstd")]
        Codec::Zstd => {
            let raw = zstd::bulk::decompress(bytes, size).map_err(|_| Error::Compression)?;
            if raw.len() != size {
                return Err(Error::Compression);
            }
            Ok(Cow::Owned(raw))
        }
    }
}
fn admits(scores: &BTreeSet<u16>, score: u16) -> bool {
    scores.len() < MAX_SCORES || scores.contains(&score)
}
pub fn pack(source: &[u8], mode: Mode, codec: Codec, limit: usize) -> Result<(Vec<u8>, Stats), Error> {
    if !(1..=MAX_ROWS).contains(&limit) {
        return Err(Error::Format("block row limit"));
    }
    let (rules, input) = source_rows(source)?;
    let mut frames = Vec::new();
    let mut payloads = Vec::new();
    let mut stats = Stats { rows: input.len(), key_bytes: input.len() * RECORD, ..Stats::default() };
    let mut first = 0;
    while first < input.len() {
        let mut scores = BTreeSet::new();
        let mut last = first;
        while last < input.len() && last - first < limit && admits(&scores, input[last].points) {
            scores.insert(input[last].points);
            last += 1;
        }
        let scores: Vec<_> = scores.into_iter().collect();
        let mut raw = Vec::new();
        raw.extend((scores.len() as u16).to_le_bytes());
        for v in &scores {
            raw.extend(v.to_le_bytes());
        }
        stats.dictionary_bytes += raw.len();
        stats.max_scores = stats.max_scores.max(scores.len());
        for r in &input[first..last] {
            let ids = root_ids(ObsKey { rules, bytes: r.key })?;
            let actual = ids.binary_search(&r.action).map_err(|_| Error::Actions)?;
            let ordinal = if mode == Mode::Recommend { actual } else { 0 };
            raw.extend(packed_row(r.key, scores.binary_search(&r.points).unwrap(), ordinal)?);
        }
        let enc = encode(codec, &raw)?;
        frames.push(Frame { first: input[first].key, offset: 0, stored: enc.len(), raw: raw.len(), rows: last - first, crc: crc(&[&raw]) });
        stats.raw_block_bytes += raw.len();
        stats.stored_block_bytes += enc.len();
        payloads.push(enc);
        first = last;
    }
    stats.blocks = frames.len();
    let mut out = Vec::new();
    out.extend(PACK_MAGIC);
    out.extend(magic(rules));
    out.extend([u8::from(mode == Mode::Recommend), u8::from(codec == Codec::Zstd), 0, 0]);
    out.extend(u32::try_from(stats.rows).map_err(|_| Error::Format("rows fit u32"))?.to_le_bytes());
    out.extend(u32::try_from(stats.blocks).map_err(|_| Error::Format("blocks fit u32"))?.to_le_bytes());
    out.extend((limit as u32).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    let mut at = add(HDR, frames.len().checked_mul(INDEX).ok_or(Error::Format("index overflow"))?)?;
    for f in &frames {
        out.extend(f.first);
        out.extend((at as u64).to_le_bytes());
        out.extend((f.stored as u32).to_le_bytes());
        out.extend((f.raw as u32).to_le_bytes());
        out.extend((f.rows as u32).to_le_bytes());
        out.extend(f.crc.to_le_bytes());
        at = add(at, f.stored)?;
    }
    let digest = crc(&[&out[..HDR - 4], &out[HDR..]]);
    out[HDR - 4..HDR].copy_from_slice(&digest.to_le_bytes());
    for bytes in payloads {
        out.extend(bytes);
    }
    Ok((out, stats))
}
struct PackedIndex {
    rules: RuleSet,
    mode: Mode,
    codec: Codec,
    frames: Vec<Frame>,
    rows: usize,
}

fn parse_index(bytes: &[u8], file_len: usize) -> Result<PackedIndex, Error> {
    if bytes.get(..8) != Some(PACK_MAGIC.as_slice()) {
        return Err(Error::Format("magic"));
    }
    let rules = bytes.get(8..16).and_then(rules_of).ok_or(Error::Format("source model"))?;
    let flags = bytes.get(16..20).ok_or(Error::Format("flags"))?;
    let mode = match flags[0] {
        0 => Mode::ScoreOnly,
        1 => Mode::Recommend,
        _ => return Err(Error::Format("mode")),
    };
    let codec = match flags[1] {
        0 => Codec::Plain,
        1 => Codec::Zstd,
        _ => return Err(Error::Format("codec")),
    };
    if flags[2..] != [0, 0] {
        return Err(Error::Format("reserved flags"));
    }
    let rows = wide(bytes, 20)? as usize;
    let blocks = wide(bytes, 24)? as usize;
    let limit = wide(bytes, 28)? as usize;
    if rows == 0 || blocks == 0 || blocks > rows || !(1..=MAX_ROWS).contains(&limit) {
        return Err(Error::Format("row or block count"));
    }
    let after = add(HDR, blocks.checked_mul(INDEX).ok_or(Error::Format("index overflow"))?)?;
    let index = bytes.get(HDR..after).ok_or(Error::Format("short index"))?;
    if wide(bytes, 32)? != crc(&[&bytes[..HDR - 4], index]) {
        return Err(Error::Integrity);
    }
    let mut at = after;
    let mut total = 0;
    let mut frames: Vec<Frame> = Vec::with_capacity(blocks);
    for e in index.as_chunks::<INDEX>().0 {
        let first: Key = e[..9].try_into().unwrap();
        let offset = ext(e, 9)?;
        let stored = wide(e, 17)? as usize;
        let raw = wide(e, 21)? as usize;
        let count = wide(e, 25)? as usize;
        if offset != at
            || stored == 0
            || !(1..=limit).contains(&count)
            || !(2 + RECORD * count + 2..=2 + RECORD * count + 2 * count.min(MAX_SCORES)).contains(&raw)
            || !(ObsKey { rules, bytes: first }).structurally_valid()
            || frames.last().is_some_and(|p| p.first >= first)
        {
            return Err(Error::Format("frame metadata"));
        }
        at = add(at, stored)?;
        if at > file_len {
            return Err(Error::Format("truncated frame"));
        }
        total = add(total, count)?;
        frames.push(Frame { first, offset, stored, raw, rows: count, crc: wide(e, 29)? });
    }
    if at != file_len || total != rows {
        return Err(Error::Format("table totals"));
    }
    Ok(PackedIndex { rules, mode, codec, frames, rows })
}

impl<'a> PackedTable<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, Error> {
        Ok(Self { bytes, index: parse_index(bytes, bytes.len())? })
    }

    pub fn rules(&self) -> RuleSet {
        self.index.rules
    }
    pub fn rows(&self) -> usize {
        self.index.rows
    }
    pub fn mode(&self) -> Mode {
        self.index.mode
    }
    pub fn codec(&self) -> Codec {
        self.index.codec
    }
    fn unpack(&self, i: usize) -> Result<Cow<'_, [u8]>, Error> {
        let f = &self.index.frames[i];
        unpack_frame(self.index.codec, f, &self.bytes[f.offset..f.offset + f.stored])
    }

    pub fn lookup_key(&self, key: Key) -> Result<Option<Value>, Error> {
        let k = ObsKey { rules: self.index.rules, bytes: key };
        let Some(i) = self.index.frame_for(k) else { return Ok(None) };
        let raw = self.unpack(i)?;
        search_frame(k, &raw, &self.index.frames[i], self.index.mode)
    }

    pub fn lookup(&self, view: &Observation) -> Result<Option<Recommendation>, Error> {
        let Some(key) = ObsKey::from_observation(view).filter(|k| k.rules == self.index.rules) else { return Ok(None) };
        self.lookup_key(key.bytes)?.map(|value| recommendation(view, key, value)).transpose()
    }

    /// Offline whole-table proof. One-frame-at-a-time full byte parity, then
    /// optional native parity of legal menus, not solving continuations.
    pub fn verify(&self, source: &[u8], native: bool) -> Result<usize, Error> {
        let PackedIndex { rules, mode, ref frames, rows, .. } = self.index;
        let (source_rules, reference) = source_rows(source)?;
        if source_rules != rules || reference.len() != rows {
            return Err(Error::Format("source rules or row count"));
        }
        let mut offset = 0;
        let mut native_worlds = 0;
        for (i, f) in frames.iter().enumerate() {
            let raw = self.unpack(i)?;
            let n = short(&raw, 0)? as usize;
            let scores = &raw[2..2 + 2 * n];
            let mut prior = None;
            for p in scores.as_chunks::<2>().0 {
                let v = u16::from_le_bytes(*p);
                if v > 2 * POINT || prior.is_some_and(|x| x >= v) {
                    return Err(Error::Format("dictionary order"));
                }
                prior = Some(v);
            }
            for (record, s) in raw[2 + 2 * n..].as_chunks::<RECORD>().0.iter().zip(&reference[offset..offset + f.rows]) {
                let key = unpack_key(record)?;
                if key != s.key {
                    return Err(Error::Integrity);
                }
                let k = ObsKey { rules, bytes: key };
                let ids = root_ids(k)?;
                let v = value_for(record, scores, &ids, mode)?;
                if v.points != s.points || v.action_id != if mode == Mode::Recommend { Some(s.action) } else { None } {
                    return Err(Error::Integrity);
                }
                if native {
                    let mut valid = true;
                    super::worlds(k, |g| {
                        native_worlds += 1;
                        let view = g.observation();
                        let mut visible = Vec::new();
                        for a in &view.legal_actions {
                            if let Some(id) = action_id(a, &view.own_hand, &view.players[view.seat].open) {
                                visible.push(id)
                            } else {
                                valid = false
                            }
                        }
                        visible.sort_unstable();
                        visible.dedup();
                        valid &= visible == ids && ObsKey::from_observation(&view) == Some(k);
                    });
                    if !valid {
                        return Err(Error::Actions);
                    }
                }
            }
            offset += f.rows;
        }
        Ok(native_worlds)
    }
}

impl PackedIndex {
    /// The only frame which can hold this key. None for the other rules.
    fn frame_for(&self, key: ObsKey) -> Option<usize> {
        if key.rules != self.rules || !key.structurally_valid() {
            return None;
        }
        self.frames.partition_point(|frame| frame.first <= key.bytes).checked_sub(1)
    }
}

fn unpack_frame<'a>(codec: Codec, f: &Frame, stored: &'a [u8]) -> Result<Cow<'a, [u8]>, Error> {
    let raw = decode(codec, stored, f.raw)?;
    if crc(&[&raw]) != f.crc {
        return Err(Error::Integrity);
    }
    let n = short(&raw, 0)? as usize;
    if n == 0 || n > MAX_SCORES || 2 + 2 * n + f.rows * RECORD != raw.len() {
        return Err(Error::Format("frame dictionary count"));
    }
    if unpack_key(&raw[2 + 2 * n..])? != f.first {
        return Err(Error::Format("first key mismatch"));
    }
    Ok(raw)
}

fn search_frame(k: ObsKey, raw: &[u8], frame: &Frame, mode: Mode) -> Result<Option<Value>, Error> {
    let key = k.bytes;
    let n = short(raw, 0)? as usize;
    let scores = &raw[2..2 + 2 * n];
    let data = &raw[2 + 2 * n..];
    let (mut lo, mut hi) = (0, frame.rows);
    while lo < hi {
        let m = (lo + hi) / 2;
        let r = &data[m * RECORD..(m + 1) * RECORD];
        match unpack_key(r)?.cmp(&key) {
            std::cmp::Ordering::Less => lo = m + 1,
            std::cmp::Ordering::Greater => hi = m,
            std::cmp::Ordering::Equal => return value_for(r, scores, &root_ids(k)?, mode).map(Some),
        }
    }
    Ok(None)
}

fn recommendation(view: &Observation, k: ObsKey, v: Value) -> Result<Recommendation, Error> {
    let action = if let Some(action_id_expected) = v.action_id {
        let own = &view.players[view.seat];
        let mut ids = Vec::new();
        for a in &view.legal_actions {
            ids.push(action_id(a, &view.own_hand, &own.open).ok_or(Error::Actions)?);
        }
        pack_menu(&mut ids)?;
        if ids != root_ids(k)? {
            return Err(Error::Actions);
        }
        Some(
            view.legal_actions
                .iter()
                .find(|a| action_id(a, &view.own_hand, &own.open) == Some(action_id_expected))
                .ok_or(Error::Actions)?
                .clone(),
        )
    } else {
        None
    };
    Ok(Recommendation { points: v.points, action })
}

pub(crate) struct PackedFile {
    file: std::fs::File,
    index: PackedIndex,
}

impl PackedFile {
    pub(crate) fn open(path: &std::path::Path, rules: RuleSet) -> Option<Self> {
        if !path.metadata().ok()?.is_file() {
            return None;
        }
        Self::from_file(std::fs::File::open(path).ok()?, rules)
    }

    pub(crate) fn from_file(mut file: std::fs::File, rules: RuleSet) -> Option<Self> {
        use std::io::Read;
        let file_len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let mut header = [0; HDR];
        file.read_exact(&mut header).ok()?;
        if header.get(..8)? != PACK_MAGIC {
            return None;
        }
        let blocks = wide(&header, 24).ok()? as usize;
        let end = HDR.checked_add(blocks.checked_mul(INDEX)?)?;
        if end > file_len || end > 64 * 1024 * 1024 {
            return None;
        }
        let mut bytes = header.to_vec();
        bytes.try_reserve_exact(end - HDR).ok()?;
        bytes.resize(end, 0);
        file.read_exact(&mut bytes[HDR..]).ok()?;
        let index = parse_index(&bytes, file_len).ok()?;
        if index.mode != Mode::Recommend || index.rules != rules {
            return None;
        }
        Some(Self { file, index })
    }

    pub(crate) fn lookup(&mut self, view: &Observation, key: ObsKey) -> Option<Recommendation> {
        use std::io::{Read, Seek, SeekFrom};
        let frame = &self.index.frames[self.index.frame_for(key)?];
        if frame.stored > 1024 * 1024 {
            return None;
        }
        let mut stored = Vec::new();
        stored.try_reserve_exact(frame.stored).ok()?;
        stored.resize(frame.stored, 0);
        self.file.seek(SeekFrom::Start(frame.offset as u64)).ok()?;
        self.file.read_exact(&mut stored).ok()?;
        let raw = unpack_frame(self.index.codec, frame, &stored).ok()?;
        let value = search_frame(key, &raw, frame, self.index.mode).ok()??;
        recommendation(view, key, value).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bit_extremes_and_derived_count() {
        let key = [0x43, 0x65, 0x87, 0x03, 0, 0, 1, 0, 20]; // 6 live, one own + 5 unknown
        let r = packed_row(key, 1023, 15).unwrap();
        assert_eq!(r.len(), 10);
        assert_eq!(&r[8..], &[252, 255]);
        assert_eq!(unpack_key(&r).unwrap(), key);
        assert!(packed_row(key, 1024, 0).is_err());
        assert!(packed_row(key, 0, 16).is_err());
    }
    #[test]
    fn dictionary_overflow_admits_existing_but_demands_split() {
        let scores: BTreeSet<_> = (0..1024).collect();
        assert!(admits(&scores, 1023));
        assert!(!admits(&scores, 1024));
        for rules in [RuleSet::Standard, RuleSet::House] {
            let mut keys: Vec<_> = super::super::rank_groups(rules, 3)
                .into_iter()
                .flat_map(|group| super::super::group_keys(rules, group, super::super::ALL_CATEGORIES))
                .take(1025)
                .collect();
            keys.sort_unstable_by(|a, b| a.compare(*b));
            let mut src = magic(rules).to_vec();
            src.extend((keys.len() as u32).to_le_bytes());
            for (i, k) in keys.iter().enumerate() {
                src.extend(k.bytes);
                src.extend((i as u16).to_le_bytes());
                src.push(root_ids(*k).unwrap()[0]);
            }
            let (b, stats) = pack(&src, Mode::Recommend, Codec::Plain, 2048).unwrap();
            assert_eq!((stats.blocks, stats.max_scores), (2, 1024));
            PackedTable::open(&b).unwrap().verify(&src, false).unwrap();
        }
    }
    #[test]
    fn ordinal_overflow_and_dedup() {
        let mut list: Vec<_> = (1..=16).collect();
        pack_menu(&mut list).unwrap();
        list.push(16);
        pack_menu(&mut list).unwrap();
        list.push(17);
        assert_eq!(pack_menu(&mut list), Err(Error::Actions));
    }
    #[test]
    fn score_only_zero_miss_and_corruption_are_distinct() {
        use crate::{Card, Rank, Suit};
        let a = [Card::new(Rank::Three, Suit::Spades)];
        let b = [Card::new(Rank::Four, Suit::Spades)];
        let all: Vec<_> = a.iter().chain(&b).copied().collect();
        for rules in [RuleSet::Standard, RuleSet::House] {
            let k = super::super::key(rules, super::super::pack(super::super::ranks(&all, false)), [&a, &b, &[], &[]], [0, 0], 0);
            let mut raw = magic(rules).to_vec();
            raw.extend(1u32.to_le_bytes());
            raw.extend(k.bytes);
            raw.extend([0, 0, 1]);
            let (p, _) = pack(&raw, Mode::ScoreOnly, Codec::Plain, 8).unwrap();
            let t = PackedTable::open(&p).unwrap();
            assert_eq!(t.lookup_key(k.bytes).unwrap(), Some(Value { points: 0, action_id: None }));
            let other = super::super::key(rules, super::super::pack(super::super::ranks(&all, false)), [&b, &a, &[], &[]], [0, 0], 0);
            assert!(t.lookup_key(other.bytes).unwrap().is_none());
            let mut bad = p.clone();
            *bad.last_mut().unwrap() ^= 1;
            assert_eq!(PackedTable::open(&bad).unwrap().lookup_key(k.bytes), Err(Error::Integrity));
            assert!(PackedTable::open(&p[..p.len() - 1]).is_err());
            let mut bad_index = p.clone();
            bad_index[HDR] ^= 1;
            assert!(matches!(PackedTable::open(&bad_index), Err(Error::Integrity)));
            assert_eq!(crc(&[b"1234", b"56789"]), 0xcbf43926);
            super::super::worlds(k, |g| {
                assert_eq!(t.lookup(&g.observation()).unwrap(), Some(Recommendation { points: 0, action: None }));
            });
            let (p, _) = pack(&raw, Mode::Recommend, Codec::Plain, 8).unwrap();
            let t = PackedTable::open(&p).unwrap();
            super::super::worlds(k, |g| {
                let v = g.observation();
                assert_eq!(t.lookup(&v).unwrap(), Some(Recommendation { points: 0, action: Some(v.legal_actions[0].clone()) }));
            });
        }
    }
    #[test]
    fn exactly_six_live_gives_16_distinct_engine_choices() {
        use crate::{Card, Rank, Suit};
        let own = vec![
            Card::new(Rank::Three, Suit::Spades),
            Card::new(Rank::Three, Suit::Hearts),
            Card::new(Rank::Three, Suit::Clubs),
            Card::new(Rank::Three, Suit::Diamonds),
            Card::new(Rank::Four, Suit::Spades),
        ];
        let opp = [Card::new(Rank::Five, Suit::Spades)];
        let all: Vec<_> = own.iter().chain(&opp).copied().collect();
        for rules in [RuleSet::Standard, RuleSet::House] {
            let k = super::super::key(rules, super::super::pack(super::super::ranks(&all, false)), [&own, &opp, &[], &[]], [0, 0], 0);
            let ids = root_ids(k).unwrap();
            assert_eq!(ids.len(), 16);
            super::super::worlds(k, |g| {
                let o = g.observation();
                let mut live: Vec<_> = o.legal_actions.iter().map(|a| action_id(a, &o.own_hand, &[]).unwrap()).collect();
                pack_menu(&mut live).unwrap();
                assert_eq!(live, ids);
            });
        }
    }
}
