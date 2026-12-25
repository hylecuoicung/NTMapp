//! A byte-budgeted LRU cache of decoded/rendered frames, shared by monitors, thumbnails and export.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use filmcraft_frame::VideoFrame;

struct Entry {
    frame: Arc<VideoFrame>,
    bytes: usize,
    stamp: u64,
    /// When it was last asked for, in a cache that keeps what is in use.
    used: Option<Instant>,
}

struct Inner<K> {
    map: HashMap<K, Entry>,
    bytes: usize,
    clock: u64,
    hits: u64,
    misses: u64,
}

pub struct FrameCache<K: Eq + Hash + Clone = (u64, i64, u16)> {
    inner: Mutex<Inner<K>>,
    budget: AtomicUsize,
    /// NTMapp: see [`Self::keeping_in_use`].
    in_use: Option<Duration>,
}

impl<K: Eq + Hash + Clone> FrameCache<K> {
    pub fn new(budget_bytes: usize) -> Self {
        Self { inner: Mutex::new(Inner { map: HashMap::new(), bytes: 0, clock: 0, hits: 0, misses: 0 }), budget: AtomicUsize::new(budget_bytes), in_use: None }
    }

    /// NTMapp: frames asked for within `time` are in use and stay, up to twice the budget. When the
    /// layers of one picture need more than the budget, the oldest is always the one needed next,
    /// so each would be made again for every picture.
    pub fn keeping_in_use(mut self, time: Duration) -> Self {
        // the browser has no `Instant`
        self.in_use = (!cfg!(target_arch = "wasm32")).then_some(time);
        self
    }

    fn now(&self) -> Option<Instant> {
        self.in_use.map(|_| Instant::now())
    }

    pub fn get(&self, k: &K) -> Option<Arc<VideoFrame>> {
        let now = self.now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.clock += 1;
        let c = g.clock;
        match g.map.get_mut(k) {
            Some(e) => {
                e.stamp = c;
                e.used = now;
                let f = e.frame.clone();
                g.hits += 1;
                Some(f)
            }
            None => {
                g.misses += 1;
                None
            }
        }
    }

    /// Keep `frame` under `k`, dropping the least recently used frames past the budget. NTMapp:
    /// never the one just kept, so that one larger than the budget is not made again each time it
    /// is asked for.
    pub fn insert(&self, k: K, frame: Arc<VideoFrame>) {
        let bytes = frame.byte_size();
        let (budget, now) = (self.budget(), self.now());
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.clock += 1;
        let stamp = g.clock;
        if let Some(old) = g.map.insert(k, Entry { frame, bytes, stamp, used: now }) {
            g.bytes -= old.bytes;
        }
        g.bytes += bytes;
        if g.bytes > budget {
            // Evict oldest entries until under 90% of budget.
            let in_use = |e: &Entry| self.in_use.zip(now.zip(e.used)).is_some_and(|(time, (now, used))| now.saturating_duration_since(used) < time);
            let mut v: Vec<(u64, K, usize, bool)> =
                g.map.iter().filter(|(_, e)| e.stamp != stamp).map(|(k, e)| (e.stamp, k.clone(), e.bytes, in_use(e))).collect();
            v.sort_unstable_by_key(|x| x.0);
            let target = budget - budget / 10;
            for (_, k, b, in_use) in v {
                if g.bytes <= target || (in_use && g.bytes <= budget.saturating_mul(2)) {
                    break;
                }
                g.map.remove(&k);
                g.bytes -= b;
            }
        }
    }

    pub fn get_or_insert_with<E>(&self, k: K, f: impl FnOnce() -> Result<Arc<VideoFrame>, E>) -> Result<Arc<VideoFrame>, E> {
        if let Some(v) = self.get(&k) {
            return Ok(v);
        }
        let v = f()?;
        self.insert(k, v.clone());
        Ok(v)
    }

    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.map.clear();
        g.bytes = 0;
    }

    /// Drop one entry (nothing happens when `k` is not cached).
    pub fn remove(&self, k: &K) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = g.map.remove(k) {
            g.bytes -= e.bytes;
        }
    }

    /// Bytes of the frames held.
    pub fn bytes(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).bytes
    }

    pub fn budget(&self) -> usize {
        self.budget.load(Ordering::Relaxed)
    }

    /// NTMapp: frames past a smaller budget go when the next one comes in.
    pub fn set_budget(&self, bytes: usize) {
        self.budget.store(bytes, Ordering::Relaxed);
    }

    pub fn retain(&self, mut keep: impl FnMut(&K) -> bool) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut freed = 0;
        g.map.retain(|k, e| {
            let k2 = keep(k);
            if !k2 {
                freed += e.bytes;
            }
            k2
        });
        g.bytes -= freed;
    }

    /// (entries, bytes, hits, misses)
    pub fn stats(&self) -> (usize, usize, u64, u64) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        (g.map.len(), g.bytes, g.hits, g.misses)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_lru() {
        let c: FrameCache<u32> = FrameCache::new(4 * 4 * 3);
        for i in 0..3 {
            c.insert(i, Arc::new(VideoFrame::rgba8(2, 2, vec![0; 16])));
        }
        assert!(c.get(&0).is_some()); // touch 0
        c.insert(3, Arc::new(VideoFrame::rgba8(2, 2, vec![0; 16])));
        assert!(c.get(&0).is_some());
        assert!(c.get(&1).is_none());
        assert!(c.stats().1 <= 48);
    }

    fn sixteen_bytes() -> Arc<VideoFrame> {
        Arc::new(VideoFrame::rgba8(2, 2, vec![0; 16]))
    }

    /// Layers that need more than the budget together are not made again for every picture, up to
    /// a limit; once they are no longer shown the budget holds.
    #[test]
    fn frames_in_use_stay_past_the_budget_for_a_while() {
        let kept = |time: Duration, frames: u32| {
            let c: FrameCache<u32> = FrameCache::new(40).keeping_in_use(time);
            (0..frames).for_each(|i| c.insert(i, sixteen_bytes()));
            (0..frames).filter(|i| c.get(i).is_some()).collect::<Vec<_>>()
        };
        assert_eq!(kept(Duration::from_secs(3600), 4), [0, 1, 2, 3]);
        assert_eq!(kept(Duration::from_secs(3600), 6), [1, 2, 3, 4, 5], "twice the budget at most");
        assert_eq!(kept(Duration::ZERO, 4), [2, 3], "none of them in use any more");
    }

    #[test]
    fn a_frame_larger_than_the_budget_stays_until_the_next_one() {
        let c: FrameCache<u32> = FrameCache::new(8);
        c.insert(0, sixteen_bytes());
        assert!(c.get(&0).is_some());
        c.insert(1, sixteen_bytes());
        assert!(c.get(&0).is_none() && c.get(&1).is_some());
        assert_eq!(c.bytes(), 16);
    }
}
