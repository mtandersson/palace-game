//! Keep the compressed file in the browser and copy only the index and selected frames.
use super::*;
use std::cell::RefCell;

#[link(wasm_import_module = "env")]
extern "C" {
    fn table_revision(standard: u32) -> u32;
    fn table_size(standard: u32) -> usize;
    fn table_read(standard: u32, at: usize, dst: *mut u8, len: usize) -> bool;
}

const STANDARD: u32 = super::super::STANDARD_TABLE as u32;

fn read(at: usize, len: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; len];
    // SAFETY: JS copies synchronously into this live slice and retains no pointer.
    unsafe { table_read(STANDARD, at, bytes.as_mut_ptr(), len) }.then_some(bytes)
}

struct Cache {
    revision: u32,
    index: PackedIndex,
    last: Option<(ObsKey, Option<Value>)>,
}

impl Cache {
    fn open(revision: u32) -> Option<Self> {
        // SAFETY: size is a scalar supplied by the browser loader.
        let len = unsafe { table_size(STANDARD) };
        let blocks = wide(&read(0, HDR)?, 24).ok()? as usize;
        let end = HDR.checked_add(blocks.checked_mul(INDEX)?)?;
        if end > len || end > 64 * 1024 * 1024 {
            return None;
        }
        let index = parse_index(&read(0, end)?, len).ok()?;
        if index.mode != Mode::Recommend {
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
        let frames = &self.index.frames;
        let frame = &frames[frame_for(frames, key)?];
        let stored = read(frame.offset, frame.stored)?;
        let raw = unpack_frame(self.index.codec, frame, &stored).ok()?;
        let value = search_frame(key, &raw, frame, self.index.mode).ok()?;
        self.last = Some((key, value.clone()));
        value
    }
}

pub(crate) fn lookup(view: &Observation, key: ObsKey) -> Option<Recommendation> {
    thread_local! { static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) }; }
    // SAFETY: zero indicates no verified table for this ruleset.
    let revision = unsafe { table_revision(STANDARD) };
    CACHE.with_borrow_mut(|cache| {
        if revision == 0 {
            *cache = None;
            return None;
        }
        if cache.as_ref().is_none_or(|c| c.revision != revision) {
            *cache = Cache::open(revision);
        }
        recommendation(view, key, cache.as_mut()?.find(key)?).ok()
    })
}
