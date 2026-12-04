//! A bounded, in-process cache of event-sourced aggregate states.
//!
//! An event stream only grows, so a state folded at version `v` stays a correct prefix forever.
//! The runtime keeps `(version, state)` per stream and on the next command reads only the events
//! after `v` ([`Store::load_enriched_after`](crate::Store::load_enriched_after)). A stale entry
//! is harmless: optimistic concurrency still rejects a write based on it, and the next load
//! catches up from the store.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Mutex;

type Key = (&'static str, String);
type Entry = (u64, Box<dyn Any + Send + Sync>);

/// Two generations of entries. Lookups check the new generation, then the old one (and promote
/// a hit). When the new generation reaches half the capacity, the old one is dropped and the
/// new one takes its place. That bounds memory at `capacity` entries with O(1) work per
/// operation, and keeps recently used streams, which is all a command path needs.
pub(crate) struct StateCache {
    half: usize,
    inner: Mutex<Generations>,
}

#[derive(Default)]
struct Generations {
    young: HashMap<Key, Entry>,
    old: HashMap<Key, Entry>,
}

impl StateCache {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            half: (capacity / 2).max(1),
            inner: Mutex::new(Generations::default()),
        }
    }

    /// A clone of the cached state of `(aggregate, id)` and its version.
    pub(crate) fn get<A: Clone + 'static>(
        &self,
        aggregate: &'static str,
        id: &str,
    ) -> Option<(u64, A)> {
        let mut inner = self.inner.lock().ok()?;
        let key = (aggregate, id.to_owned());
        if let Some((version, state)) = inner.young.get(&key) {
            return state.downcast_ref::<A>().map(|s| (*version, s.clone()));
        }
        let entry = inner.old.remove(&key)?;
        let found = entry.1.downcast_ref::<A>().map(|s| (entry.0, s.clone()));
        self.insert_locked(&mut inner, key, entry);
        found
    }

    /// Remembers `state` at `version`, unless a newer version is already cached.
    pub(crate) fn put<A: Send + Sync + 'static>(
        &self,
        aggregate: &'static str,
        id: &str,
        version: u64,
        state: A,
    ) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let key = (aggregate, id.to_owned());
        let newer = inner
            .young
            .get(&key)
            .or_else(|| inner.old.get(&key))
            .is_some_and(|(cached, _)| *cached > version);
        if !newer {
            inner.old.remove(&key);
            self.insert_locked(&mut inner, key, (version, Box::new(state)));
        }
    }

    /// Forgets one stream (after its data turned out not to match the cache).
    pub(crate) fn forget(&self, aggregate: &'static str, id: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            let key = (aggregate, id.to_owned());
            inner.young.remove(&key);
            inner.old.remove(&key);
        }
    }

    fn insert_locked(&self, inner: &mut Generations, key: Key, entry: Entry) {
        if inner.young.len() >= self.half && !inner.young.contains_key(&key) {
            inner.old = std::mem::take(&mut inner.young);
        }
        inner.young.insert(key, entry);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        let inner = self.inner.lock().unwrap();
        inner.young.len() + inner.old.len()
    }
}

#[cfg(test)]
mod tests {
    use super::StateCache;

    #[test]
    fn keeps_recent_entries_and_stays_bounded() {
        let cache = StateCache::new(4);
        for n in 0..10u64 {
            cache.put("A", &n.to_string(), n, n);
        }
        assert!(cache.len() <= 4);
        assert_eq!(cache.get::<u64>("A", "9"), Some((9, 9)));
        assert_eq!(cache.get::<u64>("A", "0"), None);
    }

    #[test]
    fn never_replaces_a_newer_version() {
        let cache = StateCache::new(8);
        cache.put("A", "x", 5, 50u64);
        cache.put("A", "x", 3, 30u64);
        assert_eq!(cache.get::<u64>("A", "x"), Some((5, 50)));
        cache.forget("A", "x");
        assert_eq!(cache.get::<u64>("A", "x"), None);
    }

    #[test]
    fn a_hit_in_the_old_generation_is_promoted() {
        let cache = StateCache::new(4);
        cache.put("A", "keep", 1, 1u64);
        cache.put("A", "b", 1, 2u64);
        cache.put("A", "c", 1, 3u64); // `keep` and `b` move to the old generation
        assert_eq!(cache.get::<u64>("A", "keep"), Some((1, 1)));
        cache.put("A", "d", 1, 4u64);
        cache.put("A", "e", 1, 5u64);
        assert_eq!(cache.get::<u64>("A", "keep"), Some((1, 1)));
    }
}
