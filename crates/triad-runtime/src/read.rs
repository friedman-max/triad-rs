//! Read queries for the dev dashboard: stream lists, a filtered log, and projection pages.
//!
//! [`Store::read_all`](crate::Store::read_all) stays the gap-aware reader projections use.
//! `read_filtered` returns committed rows that match a filter and stops before an open hole,
//! so a page cannot show a later row while an earlier position might still be filled.
//! A hole Postgres can prove empty is skipped. The histogram and the facet lists are not
//! cut there; the page still reads [`Store::gap_wait`](crate::Store::gap_wait).

use crate::store::LogRecord;

/// The most rows one page returns. A request for more is cut down to this.
pub const PAGE_CAP: u32 = 500;

/// Page size when the caller passes `0`.
pub const DEFAULT_PAGE: u32 = 50;

/// The most buckets a histogram draws.
pub const HISTOGRAM_CAP: u32 = 60;

/// Cuts a requested page size down to [`PAGE_CAP`], and uses [`DEFAULT_PAGE`] for `0`.
#[must_use]
pub fn page_limit(requested: u32) -> u32 {
    let size = if requested == 0 {
        DEFAULT_PAGE
    } else {
        requested
    };
    size.min(PAGE_CAP)
}

/// One stream the store knows about.
///
/// Event-sourced and state-stored streams both appear. `version` is the stream version
/// (event count, or the state row's version). `position` is the global log position of the
/// latest event, or `0` when the stream has a state row and no log events yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamSummary {
    /// Aggregate name.
    pub aggregate: String,
    /// Stream id.
    pub id: String,
    /// Latest stream version.
    pub version: u64,
    /// Event type of the latest log row, when the stream has one.
    pub last_event: Option<String>,
    /// When the latest log row was recorded, milliseconds since the Unix epoch.
    /// `0` when the stream has no log row.
    pub updated_at_ms: i64,
    /// Global log position of the latest event. `0` when there is no log row.
    pub position: u64,
}

/// Which streams to list, in stream-id order.
///
/// The page is a keyset: pass the last id you showed as [`after_id`](Self::after_id).
#[derive(Clone, Debug)]
pub struct StreamQuery {
    /// Aggregate name. Required.
    pub aggregate: String,
    /// Case-insensitive substring of the stream id. Empty lists every id.
    pub search: String,
    /// Return ids strictly greater than this. Empty starts at the first id.
    pub after_id: String,
    /// Page size. [`page_limit`] caps it.
    pub limit: u32,
}

impl StreamQuery {
    /// The first page of `aggregate`, at the default size.
    #[must_use]
    pub fn new(aggregate: impl Into<String>) -> Self {
        Self {
            aggregate: aggregate.into(),
            search: String::new(),
            after_id: String::new(),
            limit: DEFAULT_PAGE,
        }
    }
}

/// A filtered, paged read of the global log, oldest position first.
///
/// Empty strings and `None` mean "no filter". `after_position` is exclusive, the same
/// cursor [`Store::read_all`](crate::Store::read_all) uses. `before_position` is exclusive too.
#[derive(Clone, Debug, Default)]
pub struct LogFilter {
    /// Return rows with `position` greater than this.
    pub after_position: u64,
    /// Return rows with `position` less than this.
    pub before_position: Option<u64>,
    /// Page size. [`page_limit`] caps it.
    pub limit: u32,
    /// Aggregate name.
    pub aggregate: Option<String>,
    /// Stream id.
    pub stream_id: Option<String>,
    /// Event type, the serde variant name.
    pub event_type: Option<String>,
    /// Correlation id, exact.
    pub correlation_id: Option<String>,
    /// Causation id, exact.
    pub causation_id: Option<String>,
    /// Event id, exact.
    pub event_id: Option<String>,
    /// Actor, exact.
    pub actor: Option<String>,
    /// Tenant, exact.
    pub tenant: Option<String>,
    /// Case-insensitive substring of the stream id, event type, event id, actor, tenant,
    /// correlation id, causation id, or payload text.
    pub search: Option<String>,
    /// Recorded at or after this instant, milliseconds since the Unix epoch.
    pub since_ms: Option<i64>,
    /// Recorded at or before this instant, milliseconds since the Unix epoch.
    pub until_ms: Option<i64>,
}

/// One bar of a time histogram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogBucket {
    /// Inclusive start, milliseconds since the Unix epoch.
    pub start_ms: i64,
    /// Exclusive end, except the last bucket, which includes its end.
    pub end_ms: i64,
    /// Events in the bucket.
    pub count: u64,
}

/// A histogram over recorded times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogHistogram {
    /// Buckets from earliest to latest. Empty when nothing matched.
    pub buckets: Vec<LogBucket>,
    /// `true` when the store stopped after its sample cap, so the counts are a prefix.
    pub truncated: bool,
}

/// Distinct actors and tenants seen in the log, for filter pickers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogFacets {
    /// Actor values, sorted.
    pub actors: Vec<String>,
    /// Tenant values, sorted.
    pub tenants: Vec<String>,
}

/// A page of projection rows, in row-key order.
#[derive(Clone, Debug)]
pub struct ProjectionRowsQuery {
    /// Projection name.
    pub name: String,
    /// Projection version.
    pub version: u32,
    /// Dedicated SQL table, when the projection does not use the shared JSON table.
    pub table: Option<String>,
    /// Case-insensitive substring of the row key or the row JSON.
    pub search: String,
    /// Return keys strictly greater than this. Empty starts at the first key.
    pub after_key: String,
    /// Page size. [`page_limit`] caps it.
    pub limit: u32,
}

/// `true` when `record` belongs on this filtered page.
#[must_use]
pub fn log_matches(record: &LogRecord, filter: &LogFilter) -> bool {
    if record.position <= filter.after_position {
        return false;
    }
    if filter
        .before_position
        .is_some_and(|before| record.position >= before)
    {
        return false;
    }
    if let Some(value) = filter.aggregate.as_deref().filter(|v| !v.is_empty()) {
        if record.aggregate != value {
            return false;
        }
    }
    if let Some(value) = filter.stream_id.as_deref().filter(|v| !v.is_empty()) {
        if record.stream_id != value {
            return false;
        }
    }
    if let Some(value) = filter.event_type.as_deref().filter(|v| !v.is_empty()) {
        if record.event_type != value {
            return false;
        }
    }
    if let Some(value) = filter.correlation_id.as_deref().filter(|v| !v.is_empty()) {
        if record.meta.correlation_id.as_deref() != Some(value) {
            return false;
        }
    }
    if let Some(value) = filter.causation_id.as_deref().filter(|v| !v.is_empty()) {
        if record.meta.causation_id.as_deref() != Some(value) {
            return false;
        }
    }
    if let Some(value) = filter.event_id.as_deref().filter(|v| !v.is_empty()) {
        if record.event_id != value {
            return false;
        }
    }
    if let Some(value) = filter.actor.as_deref().filter(|v| !v.is_empty()) {
        if record.meta.actor.as_deref() != Some(value) {
            return false;
        }
    }
    if let Some(value) = filter.tenant.as_deref().filter(|v| !v.is_empty()) {
        if record.meta.tenant.as_deref() != Some(value) {
            return false;
        }
    }
    if let Some(since) = filter.since_ms {
        if record.recorded_at_ms < since {
            return false;
        }
    }
    if let Some(until) = filter.until_ms {
        if record.recorded_at_ms > until {
            return false;
        }
    }
    if let Some(search) = filter.search.as_deref().filter(|v| !v.is_empty()) {
        if !log_search_hit(record, search) {
            return false;
        }
    }
    true
}

fn log_search_hit(record: &LogRecord, search: &str) -> bool {
    let needle = search.to_ascii_lowercase();
    let mut fields = vec![
        record.aggregate.as_str(),
        record.stream_id.as_str(),
        record.event_type.as_str(),
        record.event_id.as_str(),
    ];
    if let Some(actor) = record.meta.actor.as_deref() {
        fields.push(actor);
    }
    if let Some(tenant) = record.meta.tenant.as_deref() {
        fields.push(tenant);
    }
    if let Some(correlation) = record.meta.correlation_id.as_deref() {
        fields.push(correlation);
    }
    if let Some(causation) = record.meta.causation_id.as_deref() {
        fields.push(causation);
    }
    if fields
        .iter()
        .any(|field| field.to_ascii_lowercase().contains(&needle))
    {
        return true;
    }
    record
        .payload
        .to_string()
        .to_ascii_lowercase()
        .contains(&needle)
}

/// Buckets `times` into at most `buckets` bars. An empty slice is an empty histogram.
#[must_use]
pub fn histogram(times: &[i64], buckets: u32) -> Vec<LogBucket> {
    let Some(&first) = times.iter().min() else {
        return Vec::new();
    };
    let last = times.iter().copied().max().unwrap_or(first);
    let buckets = buckets.clamp(1, HISTOGRAM_CAP);
    if first == last {
        return vec![LogBucket {
            start_ms: first,
            end_ms: last.saturating_add(1),
            count: u64::try_from(times.len()).unwrap_or(u64::MAX),
        }];
    }
    let span = last.saturating_sub(first);
    let width = (span / i64::from(buckets)).max(1);
    let mut counts = vec![0_u64; buckets as usize];
    for &time in times {
        let mut index = usize::try_from((time.saturating_sub(first)) / width).unwrap_or(0);
        if index >= counts.len() {
            index = counts.len() - 1;
        }
        counts[index] = counts[index].saturating_add(1);
    }
    let bars = counts.len();
    // Keep the empty slots. Dropping them makes the few bars that remain
    // stretch across the whole chart.
    counts
        .into_iter()
        .enumerate()
        .map(|(index, count)| {
            let start = first.saturating_add(width.saturating_mul(index as i64));
            let end = if index + 1 == bars {
                last.saturating_add(1)
            } else {
                first.saturating_add(width.saturating_mul((index as i64) + 1))
            };
            LogBucket {
                start_ms: start,
                end_ms: end,
                count,
            }
        })
        .collect()
}

/// Pages `rows` (already the full set) the way [`ProjectionRowsQuery`] asks.
#[must_use]
pub fn page_projection_rows(
    mut rows: Vec<(String, serde_json::Value)>,
    query: &ProjectionRowsQuery,
) -> Vec<(String, serde_json::Value)> {
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    rows.dedup_by(|right, left| right.0 == left.0);
    if !query.after_key.is_empty() {
        rows.retain(|(key, _)| key.as_str() > query.after_key.as_str());
    }
    if !query.search.is_empty() {
        let needle = query.search.to_ascii_lowercase();
        rows.retain(|(key, doc)| {
            key.to_ascii_lowercase().contains(&needle)
                || doc.to_string().to_ascii_lowercase().contains(&needle)
        });
    }
    rows.truncate(page_limit(query.limit) as usize);
    rows
}

/// A `LIKE` pattern that matches `text` as a substring. `%`, `_` and `\` in `text` are literals.
#[must_use]
pub fn like_contains(text: &str) -> String {
    let mut out = String::from("%");
    for ch in text.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('%');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::EventMeta;
    use serde_json::json;

    fn record(position: u64, event_type: &str, payload: &str) -> LogRecord {
        LogRecord {
            position,
            event_id: format!("e{position}"),
            aggregate: "Account".into(),
            stream_id: "a1".into(),
            stream_version: position,
            schema_version: 1,
            event_type: event_type.into(),
            payload: json!(payload),
            meta: EventMeta {
                actor: Some("ada".into()),
                tenant: None,
                correlation_id: Some("corr".into()),
                causation_id: None,
            },
            recorded_at_ms: 1_000 + i64::try_from(position).unwrap_or(0),
        }
    }

    #[test]
    fn a_filter_keeps_only_matching_rows() {
        let row = record(3, "Deposited", "needle");
        let mut filter = LogFilter {
            after_position: 2,
            event_type: Some("Deposited".into()),
            search: Some("NEEDLE".into()),
            ..LogFilter::default()
        };
        assert!(log_matches(&row, &filter));
        filter.event_type = Some("Opened".into());
        assert!(!log_matches(&row, &filter));
        filter.event_type = Some("Deposited".into());
        filter.before_position = Some(3);
        assert!(!log_matches(&row, &filter));
    }

    #[test]
    fn histogram_collapses_one_instant_and_splits_a_range() {
        assert!(histogram(&[], 4).is_empty());
        let one = histogram(&[10, 10, 10], 4);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].count, 3);
        let split = histogram(&[0, 10, 20, 30], 2);
        assert_eq!(split.iter().map(|bucket| bucket.count).sum::<u64>(), 4);
        assert_eq!(split.len(), 2);
        let spread = histogram(&[0, 1], 8);
        assert_eq!(
            spread.len(),
            8,
            "empty slots stay, so two bars do not fill the chart"
        );
        assert_eq!(spread.iter().map(|bucket| bucket.count).sum::<u64>(), 2);
    }

    #[test]
    fn like_contains_escapes_wildcards() {
        assert_eq!(like_contains(r"100%_a\b"), r"%100\%\_a\\b%");
    }
}
