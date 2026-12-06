//! Stream lists and filtered log reads. Projections keep using [`Store::read_all`](triad_runtime::Store::read_all).

use sqlx::Row;
use triad_runtime::{
    LogFacets, LogFilter, LogHistogram, LogRecord, StoreError, StreamQuery, StreamSummary,
    like_contains, page_limit,
};

use crate::{LOG_SELECT, PostgresStore, backend, log_record_from_row, to_i64, to_u64};

const SAMPLE_CAP: i64 = 20_000;

const LOG_WHERE: &str = "\
position > $1 \
AND ($2::bigint IS NULL OR position < $2) \
AND ($3::text IS NULL OR aggregate = $3) \
AND ($4::text IS NULL OR stream_id = $4) \
AND ($5::text IS NULL OR event_type = $5) \
AND ($6::text IS NULL OR correlation_id = $6) \
AND ($7::text IS NULL OR causation_id = $7) \
AND ($8::text IS NULL OR event_id = $8) \
AND ($9::text IS NULL OR actor = $9) \
AND ($10::text IS NULL OR tenant = $10) \
AND ($11::text IS NULL OR stream_id ILIKE $11 ESCAPE '\\' \
     OR event_type ILIKE $11 ESCAPE '\\' \
     OR event_id ILIKE $11 ESCAPE '\\' \
     OR aggregate ILIKE $11 ESCAPE '\\' \
     OR COALESCE(actor, '') ILIKE $11 ESCAPE '\\' \
     OR COALESCE(tenant, '') ILIKE $11 ESCAPE '\\' \
     OR COALESCE(correlation_id, '') ILIKE $11 ESCAPE '\\' \
     OR COALESCE(causation_id, '') ILIKE $11 ESCAPE '\\' \
     OR payload::text ILIKE $11 ESCAPE '\\') \
AND ($12::bigint IS NULL OR recorded_at >= to_timestamp($12::double precision / 1000.0)) \
AND ($13::bigint IS NULL OR recorded_at <= to_timestamp($13::double precision / 1000.0))";

fn text(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|text| !text.is_empty())
}

fn pattern(value: &Option<String>) -> Option<String> {
    text(value).map(like_contains)
}

impl PostgresStore {
    /// Latest `stream_version` for this exact id. `0` when the log has no such stream.
    ///
    /// One indexed read of `(aggregate, stream_id)`. Not the aggregate-wide `DISTINCT ON`
    /// used by [`Self::streams_page`].
    pub(crate) async fn one_stream_version(
        &self,
        aggregate: &str,
        id: &str,
    ) -> Result<u64, StoreError> {
        let version: Option<i64> = sqlx::query_scalar(
            "SELECT stream_version FROM triad_log \
             WHERE aggregate = $1 AND stream_id = $2 \
             ORDER BY position DESC \
             LIMIT 1",
        )
        .bind(aggregate)
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(backend)?;
        match version {
            Some(version) => to_u64(version),
            None => Ok(0),
        }
    }

    pub(crate) async fn streams_page(
        &self,
        query: &StreamQuery,
    ) -> Result<Vec<StreamSummary>, StoreError> {
        let search = if query.search.is_empty() {
            None
        } else {
            Some(like_contains(&query.search))
        };
        let after = if query.after_id.is_empty() {
            None
        } else {
            Some(query.after_id.as_str())
        };
        // A keyset, not `DISTINCT ON` over every row of the aggregate. Each step asks the
        // `(aggregate, stream_id, position DESC)` index for the next id, then that id's latest
        // row. State rows with no log event are merged in the same id order.
        let rows = sqlx::query(
            "WITH RECURSIVE ids AS ( \
               ( \
                 SELECT id, 1 AS n FROM ( \
                   ( \
                     SELECT stream_id AS id FROM triad_log \
                     WHERE aggregate = $1 \
                       AND ($3::text IS NULL OR stream_id > $3) \
                       AND ($2::text IS NULL OR stream_id ILIKE $2 ESCAPE '\\') \
                     ORDER BY stream_id \
                     LIMIT 1 \
                   ) \
                   UNION ALL \
                   ( \
                     SELECT stream_id FROM triad_states \
                     WHERE aggregate = $1 \
                       AND ($3::text IS NULL OR stream_id > $3) \
                       AND ($2::text IS NULL OR stream_id ILIKE $2 ESCAPE '\\') \
                       AND NOT EXISTS ( \
                         SELECT 1 FROM triad_log l \
                         WHERE l.aggregate = triad_states.aggregate \
                           AND l.stream_id = triad_states.stream_id \
                       ) \
                     ORDER BY stream_id \
                     LIMIT 1 \
                   ) \
                 ) first_id \
                 ORDER BY id \
                 LIMIT 1 \
               ) \
               UNION ALL \
               SELECT next.id, ids.n + 1 \
               FROM ids \
               JOIN LATERAL ( \
                 SELECT id FROM ( \
                   ( \
                     SELECT stream_id AS id FROM triad_log \
                     WHERE aggregate = $1 \
                       AND stream_id > ids.id \
                       AND ($2::text IS NULL OR stream_id ILIKE $2 ESCAPE '\\') \
                     ORDER BY stream_id \
                     LIMIT 1 \
                   ) \
                   UNION ALL \
                   ( \
                     SELECT stream_id FROM triad_states \
                     WHERE aggregate = $1 \
                       AND stream_id > ids.id \
                       AND ($2::text IS NULL OR stream_id ILIKE $2 ESCAPE '\\') \
                       AND NOT EXISTS ( \
                         SELECT 1 FROM triad_log l \
                         WHERE l.aggregate = triad_states.aggregate \
                           AND l.stream_id = triad_states.stream_id \
                       ) \
                     ORDER BY stream_id \
                     LIMIT 1 \
                   ) \
                 ) step_id \
                 ORDER BY id \
                 LIMIT 1 \
               ) next ON true \
               WHERE ids.n < $4 \
             ) \
             SELECT ids.id AS id, \
                    COALESCE(latest.version, states.version) AS version, \
                    latest.last_event AS last_event, \
                    COALESCE(latest.updated_at_ms, 0)::bigint AS updated_at_ms, \
                    COALESCE(latest.position, 0)::bigint AS position \
             FROM ids \
             LEFT JOIN LATERAL ( \
               SELECT stream_version AS version, \
                      event_type AS last_event, \
                      (EXTRACT(EPOCH FROM recorded_at) * 1000)::bigint AS updated_at_ms, \
                      position \
               FROM triad_log \
               WHERE aggregate = $1 AND stream_id = ids.id \
               ORDER BY position DESC \
               LIMIT 1 \
             ) latest ON true \
             LEFT JOIN triad_states states \
               ON states.aggregate = $1 AND states.stream_id = ids.id \
             ORDER BY ids.id",
        )
        .bind(&query.aggregate)
        .bind(search)
        .bind(after)
        .bind(i64::from(page_limit(query.limit)))
        .fetch_all(self.pool())
        .await
        .map_err(backend)?;
        rows.iter()
            .map(|row| {
                let version: i64 = row.try_get("version").map_err(backend)?;
                let position: i64 = row.try_get("position").map_err(backend)?;
                Ok(StreamSummary {
                    aggregate: query.aggregate.clone(),
                    id: row.try_get("id").map_err(backend)?,
                    version: u64::try_from(version).map_err(backend)?,
                    last_event: row.try_get("last_event").map_err(backend)?,
                    updated_at_ms: row.try_get("updated_at_ms").map_err(backend)?,
                    position: u64::try_from(position).map_err(backend)?,
                })
            })
            .collect()
    }

    pub(crate) async fn log_page(&self, filter: &LogFilter) -> Result<Vec<LogRecord>, StoreError> {
        let sql = format!(
            "SELECT {LOG_SELECT} FROM triad_log WHERE {LOG_WHERE} ORDER BY position LIMIT $14"
        );
        let rows = bind_filter(&sql, filter)?
            .bind(i64::from(page_limit(filter.limit)))
            .fetch_all(self.pool())
            .await
            .map_err(backend)?;
        let mut records = rows
            .iter()
            .map(log_record_from_row)
            .collect::<Result<Vec<_>, _>>()?;
        // A filter can return a committed row while an earlier position is still open.
        // Drop those rows, and note the hole, the same way `read_all` stops.
        self.hide_rows_past_an_open_hole(filter.after_position, &mut records)
            .await?;
        Ok(records)
    }

    /// Removes `records` at or after the first open hole in `(after, last record]`.
    ///
    /// The scan stops at this page's last row, so it does not walk the rest of the log.
    /// A hole that Postgres can prove empty is skipped and the scan continues.
    async fn hide_rows_past_an_open_hole(
        &self,
        mut after: u64,
        records: &mut Vec<LogRecord>,
    ) -> Result<(), StoreError> {
        let Some(ceiling) = records.last().map(|record| record.position) else {
            return Ok(());
        };
        while after < ceiling {
            let Some(hole) = self.first_missing_position(after, ceiling).await? else {
                break;
            };
            match self.consider_gap(hole).await? {
                crate::GapDecision::Wait => {
                    records.retain(|record| record.position < hole);
                    break;
                }
                crate::GapDecision::Skip | crate::GapDecision::Filled(_) => after = hole,
            }
        }
        Ok(())
    }

    /// Lowest missing position in `(after, ceiling]` that still has a later row in that span.
    async fn first_missing_position(
        &self,
        after: u64,
        ceiling: u64,
    ) -> Result<Option<u64>, StoreError> {
        if ceiling <= after {
            return Ok(None);
        }
        let hole: Option<i64> = sqlx::query_scalar(
            "SELECT prev + 1 FROM ( \
               SELECT position, LAG(position, 1, $1) OVER (ORDER BY position) AS prev \
               FROM triad_log \
               WHERE position > $1 AND position <= $2 \
             ) gaps \
             WHERE position > prev + 1 \
             ORDER BY 1 \
             LIMIT 1",
        )
        .bind(to_i64(after)?)
        .bind(to_i64(ceiling)?)
        .fetch_optional(self.pool())
        .await
        .map_err(backend)?;
        hole.map(to_u64).transpose()
    }

    pub(crate) async fn log_time_histogram(
        &self,
        filter: &LogFilter,
        buckets: u32,
    ) -> Result<LogHistogram, StoreError> {
        let sql = format!(
            "SELECT (EXTRACT(EPOCH FROM recorded_at) * 1000)::bigint AS at \
             FROM triad_log WHERE {LOG_WHERE} ORDER BY recorded_at LIMIT {}",
            SAMPLE_CAP + 1
        );
        let rows = bind_filter(&sql, filter)?
            .fetch_all(self.pool())
            .await
            .map_err(backend)?;
        let truncated = rows.len() > SAMPLE_CAP as usize;
        let times: Vec<i64> = rows
            .iter()
            .take(SAMPLE_CAP as usize)
            .map(|row| row.try_get("at").map_err(backend))
            .collect::<Result<_, _>>()?;
        Ok(LogHistogram {
            buckets: triad_runtime::histogram(&times, buckets),
            truncated,
        })
    }

    pub(crate) async fn log_facet_values(&self) -> Result<LogFacets, StoreError> {
        Ok(LogFacets {
            actors: self.distinct("actor").await?,
            tenants: self.distinct("tenant").await?,
        })
    }

    async fn distinct(&self, column: &str) -> Result<Vec<String>, StoreError> {
        let column = match column {
            "actor" | "tenant" => column,
            other => {
                return Err(StoreError::Backend(format!(
                    "refusing to list unknown log column `{other}`"
                )));
            }
        };
        let sql = format!(
            "SELECT {column} FROM triad_log WHERE {column} IS NOT NULL \
             GROUP BY {column} ORDER BY {column} LIMIT 200"
        );
        let rows = sqlx::query(&sql)
            .fetch_all(self.pool())
            .await
            .map_err(backend)?;
        rows.iter()
            .map(|row| row.try_get(column).map_err(backend))
            .collect()
    }
}

fn bind_filter<'a>(
    sql: &'a str,
    filter: &'a LogFilter,
) -> Result<sqlx::query::Query<'a, sqlx::Postgres, sqlx::postgres::PgArguments>, StoreError> {
    let search = pattern(&filter.search);
    Ok(sqlx::query(sql)
        .bind(to_i64(filter.after_position)?)
        .bind(filter.before_position.map(to_i64).transpose()?)
        .bind(text(&filter.aggregate))
        .bind(text(&filter.stream_id))
        .bind(text(&filter.event_type))
        .bind(text(&filter.correlation_id))
        .bind(text(&filter.causation_id))
        .bind(text(&filter.event_id))
        .bind(text(&filter.actor))
        .bind(text(&filter.tenant))
        .bind(search)
        .bind(filter.since_ms)
        .bind(filter.until_ms))
}
