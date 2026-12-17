//! Small weighted LRU cache (icons, thumbnails): bounded by total weight.
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

pub struct Lru<K, V> {
    map: HashMap<K, (V, u64, usize)>,
    order: BTreeMap<u64, K>,
    tick: u64,
    weight: usize,
    capacity: usize,
}

impl<K: Hash + Eq + Clone, V> Lru<K, V> {
    /// Cache that keeps at most `capacity` total weight (e.g. entries with weight 1, or bytes).
    pub fn new(capacity: usize) -> Self {
        Lru { map: HashMap::new(), order: BTreeMap::new(), tick: 0, weight: 0, capacity }
    }

    /// Value for `k`, marking it most recently used.
    pub fn get(&mut self, k: &K) -> Option<&V> {
        self.tick += 1;
        let tick = self.tick;
        let (_, t, _) = self.map.get_mut(k)?;
        let old = std::mem::replace(t, tick);
        if let Some(key) = self.order.remove(&old) {
            self.order.insert(tick, key);
        }
        self.map.get(k).map(|(v, _, _)| v)
    }

    pub fn contains(&self, k: &K) -> bool {
        self.map.contains_key(k)
    }

    /// Insert (or replace) `k`; returns the values evicted to stay within capacity, oldest first.
    /// An item heavier than the whole capacity is still kept (alone).
    pub fn insert(&mut self, k: K, v: V, weight: usize) -> Vec<V> {
        let mut out = Vec::new();
        self.tick += 1;
        if let Some((old, t, w)) = self.map.remove(&k) {
            self.order.remove(&t);
            self.weight -= w;
            out.push(old);
        }
        while self.weight + weight > self.capacity {
            let Some((_, key)) = self.order.pop_first() else { break };
            if let Some((old, _, w)) = self.map.remove(&key) {
                self.weight -= w;
                out.push(old);
            }
        }
        self.order.insert(self.tick, k.clone());
        self.map.insert(k, (v, self.tick, weight));
        self.weight += weight;
        out
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn weight(&self) -> usize {
        self.weight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used() {
        let mut c = Lru::new(2);
        assert!(c.insert("a", 1, 1).is_empty());
        assert!(c.insert("b", 2, 1).is_empty());
        assert_eq!(c.get(&"a"), Some(&1)); // a is now newest
        assert_eq!(c.insert("c", 3, 1), vec![2]); // b evicted
        assert!(c.contains(&"a") && c.contains(&"c") && !c.contains(&"b"));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn replace_updates_weight_and_recency() {
        let mut c = Lru::new(10);
        c.insert("a", 1, 4);
        c.insert("b", 2, 4);
        assert_eq!(c.insert("a", 9, 2), vec![1], "old value is handed back");
        assert_eq!(c.weight(), 6);
        assert_eq!(c.insert("c", 3, 5), vec![2], "b is the oldest now");
        assert_eq!(c.get(&"a"), Some(&9));
        assert_eq!(c.weight(), 7);
    }

    #[test]
    fn weighted_capacity() {
        let mut c = Lru::new(100);
        c.insert(1, (), 40);
        c.insert(2, (), 40);
        assert_eq!(c.insert(3, (), 40).len(), 1);
        assert_eq!(c.weight(), 80);
        // heavier than everything: kept alone
        assert_eq!(c.insert(4, (), 500).len(), 2);
        assert!(c.contains(&4));
        assert_eq!(c.len(), 1);
        assert!(c.get(&9).is_none());
    }
}
