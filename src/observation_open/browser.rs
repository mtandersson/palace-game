//! Keep the compressed file in the browser and copy only the index and selected frames.
use super::*;
use std::cell::RefCell;

#[link(wasm_import_module = "env")]
extern "C" {
    fn table_revision(standard: u32) -> u32;
    fn table_size(standard: u32) -> usize;
    fn table_read(standard: u32, at: usize, dst: *mut u8, len: usize) -> bool;
}

/// The loader's number for each table.
fn slot(rules: RuleSet) -> usize {
    usize::from(rules == RuleSet::Standard)
}

fn read(rules: RuleSet, at: usize, len: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; len];
    // SAFETY: JS copies synchronously into this live slice and retains no pointer.
    unsafe { table_read(slot(rules) as u32, at, bytes.as_mut_ptr(), len) }.then_some(bytes)
}

struct Cache {
    revision: u32,
    index: PackedIndex,
    last: Option<(ObsKey, Option<Value>)>,
}

impl Cache {
    fn open(rules: RuleSet, revision: u32) -> Option<Self> {
        // SAFETY: size is a scalar supplied by the browser loader.
        let len = unsafe { table_size(slot(rules) as u32) };
        let blocks = wide(&read(rules, 0, HDR)?, 24).ok()? as usize;
        let end = HDR.checked_add(blocks.checked_mul(INDEX)?)?;
        if end > len || end > 64 * 1024 * 1024 {
            return None;
        }
        let index = parse_index(&read(rules, 0, end)?, len).ok()?;
        if index.mode != Mode::Recommend || index.rules != rules {
            return None;
        }
        Some(Self { revision, index, last: None })
    }

    fn find(&mut self, key: ObsKey) -> Option<Value> {
        if let Some((previous, value)) = &self.last {
            if *previous == key {
                return value.clone();
            }
        }
        let frame = &self.index.frames[self.index.frame_for(key)?];
        let stored = read(self.index.rules, frame.offset, frame.stored)?;
        let raw = unpack_frame(self.index.codec, frame, &stored).ok()?;
        let value = search_frame(key, &raw, frame, self.index.mode).ok()?;
        self.last = Some((key, value.clone()));
        value
    }
}

pub(crate) fn lookup(view: &Observation, key: ObsKey) -> Option<Recommendation> {
    thread_local! { static CACHES: RefCell<[Option<Cache>; 2]> = const { RefCell::new([None, None]) }; }
    // SAFETY: zero indicates no verified table for this ruleset.
    let revision = unsafe { table_revision(slot(key.rules) as u32) };
    CACHES.with_borrow_mut(|caches| {
        let cache = &mut caches[slot(key.rules)];
        if revision == 0 {
            *cache = None;
            return None;
        }
        if cache.as_ref().is_none_or(|c| c.revision != revision) {
            *cache = Cache::open(key.rules, revision);
        }
        recommendation(view, key, cache.as_mut()?.find(key)?).ok()
    })
}
