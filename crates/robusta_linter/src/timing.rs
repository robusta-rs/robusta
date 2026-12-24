// Adapted from https://github.com/oxc-project/oxc/blob/566b11b2db6b664e787e67e2199d4ffcaa31c30a/crates/oxc_linter/src/timing.rs

use std::sync::Mutex;
use std::time::{Duration, Instant};

use rustc_hash::FxHashMap;

/// The time spent in one rule's `run`, and its number of calls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuleTimingStat {
    pub duration: Duration,
    pub calls: u64,
}

impl RuleTimingStat {
    fn add(&mut self, other: Self) {
        self.duration += other.duration;
        self.calls += other.calls;
    }

    #[inline]
    pub(crate) fn time<F>(&mut self, body: F)
    where
        F: FnOnce(),
    {
        let start = Instant::now();
        body();
        self.duration += start.elapsed();
        self.calls += 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleTimingRecord {
    pub rule_name: &'static str,
    pub duration: Duration,
    pub calls: u64,
}

impl RuleTimingRecord {
    const fn new(rule_name: &'static str, stat: RuleTimingStat) -> Self {
        Self { rule_name, duration: stat.duration, calls: stat.calls }
    }

    const fn split(self) -> (&'static str, RuleTimingStat) {
        (self.rule_name, RuleTimingStat { duration: self.duration, calls: self.calls })
    }
}

/// Each rule's totals over a run, locked once per lint pass.
#[derive(Debug, Default)]
pub struct RuleTimingStore {
    timings: Mutex<FxHashMap<&'static str, RuleTimingStat>>,
}

impl RuleTimingStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one lint pass's totals.
    ///
    /// # Panics
    ///
    /// Panics if the store's mutex is poisoned.
    pub(crate) fn merge<I>(&self, records: I)
    where
        I: IntoIterator<Item = RuleTimingRecord>,
    {
        let mut records = records.into_iter().peekable();
        if records.peek().is_none() {
            return;
        }
        let mut timings = self.timings.lock().expect("rule timing store mutex poisoned");
        timings.reserve(records.size_hint().0);
        for record in records {
            let (rule_name, stat) = record.split();
            timings.entry(rule_name).or_default().add(stat);
        }
    }

    /// Every rule's totals, most expensive first.
    ///
    /// # Panics
    ///
    /// Panics if the store's mutex is poisoned.
    pub fn collect(&self) -> Vec<RuleTimingRecord> {
        let timings = self.timings.lock().expect("rule timing store mutex poisoned");
        let mut records = timings
            .iter()
            .map(|(&rule_name, &stat)| RuleTimingRecord::new(rule_name, stat))
            .collect::<Vec<_>>();
        records.sort_unstable_by(|left, right| {
            right.duration.cmp(&left.duration).then_with(|| left.rule_name.cmp(right.rule_name))
        });
        records
    }
}

/// One lint pass's totals, by each rule's index in the enabled rules.
#[derive(Debug)]
pub struct RuleTimings {
    stats: Vec<RuleTimingStat>,
}

impl RuleTimings {
    pub fn new(rules: usize) -> Self {
        Self { stats: vec![RuleTimingStat::default(); rules] }
    }

    #[inline]
    pub fn stat(&mut self, index: usize) -> &mut RuleTimingStat {
        &mut self.stats[index]
    }

    /// Add these totals to `store`, for `rules` in index order.
    pub fn merge_into<I>(self, store: &RuleTimingStore, rules: I)
    where
        I: IntoIterator<Item = &'static str>,
    {
        store.merge(
            rules
                .into_iter()
                .zip(self.stats)
                .map(|(rule_name, stat)| RuleTimingRecord::new(rule_name, stat)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "first";
    const SECOND: &str = "second";

    fn record(rule_name: &'static str, millis: u64, calls: u64) -> RuleTimingRecord {
        RuleTimingRecord::new(
            rule_name,
            RuleTimingStat { duration: Duration::from_millis(millis), calls },
        )
    }

    #[test]
    fn merging_accumulates_duration_and_calls_per_rule() {
        let store = RuleTimingStore::new();
        store.merge([record(FIRST, 3, 2), record(SECOND, 1, 1)]);
        store.merge([record(FIRST, 4, 5)]);

        let collected = store.collect();
        assert_eq!(
            collected,
            vec![record(FIRST, 7, 7), record(SECOND, 1, 1)],
            "totals accumulate and sort by descending duration",
        );
    }

    #[test]
    fn rules_that_never_ran_are_reported_with_zero_calls() {
        let store = RuleTimingStore::new();
        let mut timings = RuleTimings::new(2);
        timings.stat(0).time(|| {});
        timings.merge_into(&store, [FIRST, SECOND]);

        let collected = store.collect();
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0].rule_name, FIRST);
        assert_eq!(collected[0].calls, 1);
        assert_eq!(collected[1].rule_name, SECOND);
        assert_eq!(collected[1].calls, 0);
        assert_eq!(collected[1].duration, Duration::ZERO);
    }

    #[test]
    fn equal_durations_sort_by_rule_and_empty_merges_are_skipped() {
        let store = RuleTimingStore::new();
        store.merge(std::iter::empty());
        assert_eq!(store.collect().len(), 0);

        store.merge([record(SECOND, 2, 1), record(FIRST, 2, 1)]);
        let collected = store.collect();
        assert_eq!(collected[0].rule_name, FIRST);
        assert_eq!(collected[1].rule_name, SECOND);
    }
}
