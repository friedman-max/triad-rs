//! Server-rendered data explorer at `/_triad/x/*`.
//!
//! Lists, filters and pickers come from the catalog and the store. A query Run and a command
//! Try go through the application's route, so `authorize` and `scope` still apply.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use triad_core::Persistence;
use triad_core::catalog::Catalog;
use triad_runtime::{LogFilter, ProjectionRowsQuery, Store, StoreError, StreamQuery, page_limit};

use crate::api::{self, MountedQuery};
use crate::explore_view as view;
use crate::{Problem, Shared};

const DATASTAR: &[u8] = include_bytes!("../../triad-web/assets/datastar-1.0.4.js");
const PAGE: u32 = 50;
/// Live tails held in this process. One dashboard tab is one tail.
const MAX_OPEN_TAILS: usize = 8;
/// No matching row for this long, and the tail ends. A reload opens a new one.
const TAIL_QUIET: Duration = Duration::from_secs(120);
const TAIL_KEEPALIVE: Duration = Duration::from_secs(15);
/// Asks an EventSource client to wait before it opens another tail.
const TAIL_RETRY_MS: &str = "120000";

static OPEN_TAILS: AtomicUsize = AtomicUsize::new(0);

struct TailPermit;

impl TailPermit {
    fn try_acquire() -> Option<Self> {
        let mut current = OPEN_TAILS.load(Ordering::Acquire);
        loop {
            if current >= MAX_OPEN_TAILS {
                return None;
            }
            match OPEN_TAILS.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self),
                Err(observed) => current = observed,
            }
        }
    }
}

impl Drop for TailPermit {
    fn drop(&mut self) {
        OPEN_TAILS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) fn routes<S: Store + 'static>(
    mounted: Arc<Vec<(String, String)>>,
    queries: Arc<Vec<MountedQuery>>,
) -> Router<Shared<S>> {
    let queries_for_run = Arc::clone(&queries);
    let mounted_for_try = Arc::clone(&mounted);
    Router::new()
        .route("/_triad/datastar-1.0.4.js", get(datastar))
        .route("/_triad/x/streams", get(streams_home::<S>))
        .route("/_triad/x/streams/{aggregate}", get(stream_list::<S>))
        .route(
            "/_triad/x/streams/{aggregate}/{id}",
            get(stream_detail::<S>),
        )
        .route("/_triad/x/queries", get(queries_home::<S>))
        .route(
            "/_triad/x/queries/{name}",
            get(move |state, path, headers, query| {
                let queries = Arc::clone(&queries_for_run);
                async move { query_page(state, path, headers, query, queries).await }
            }),
        )
        .route("/_triad/x/projections", get(projections_page::<S>))
        .route("/_triad/x/projections/{name}", get(projection_rows::<S>))
        .route("/_triad/x/log", get(log_page::<S>))
        .route("/_triad/x/events", get(events_page::<S>))
        .route("/_triad/x/log/tail", get(log_tail::<S>))
        .route("/_triad/x/trace", get(trace_home::<S>))
        .route("/_triad/x/trace/{position}", get(trace_page::<S>))
        .route("/_triad/x/event/{id}", get(event_page::<S>))
        .route("/_triad/x/caused/{id}", get(event_page::<S>))
        .route("/_triad/x/correlation/{id}", get(correlation_page::<S>))
        .route("/_triad/x/find", get(find_page::<S>))
        .route(
            "/_triad/x/try/{aggregate}/{command}",
            get(move |state, path, query| {
                let mounted = Arc::clone(&mounted_for_try);
                async move { try_page(state, path, query, mounted).await }
            }),
        )
        .route("/_triad/x/ids", get(ids_json::<S>))
}

async fn datastar() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        DATASTAR,
    )
}

async fn streams_home<S: Store>(State(rt): State<Shared<S>>) -> impl IntoResponse {
    view::streams_home(rt.catalog())
}

#[derive(Deserialize, Default)]
struct PageForm {
    q: Option<String>,
    after: Option<String>,
}

async fn stream_list<S: Store>(
    State(rt): State<Shared<S>>,
    Path(aggregate): Path<String>,
    Query(form): Query<PageForm>,
) -> Response {
    if rt.catalog().aggregate(&aggregate).is_none() {
        return not_found(format!("no aggregate named `{aggregate}`"));
    }
    let search = form.q.unwrap_or_default();
    let mut query = StreamQuery::new(&aggregate);
    query.search.clone_from(&search);
    query.after_id = form.after.unwrap_or_default();
    query.limit = PAGE + 1;
    let rows = match rt.store().list_streams(&query).await {
        Ok(rows) => rows,
        Err(error) => return store_down(error),
    };
    let more = rows.len() > PAGE as usize;
    let rows: Vec<_> = rows.into_iter().take(PAGE as usize).collect();
    view::stream_list(&aggregate, &search, &rows, more).into_response()
}

#[derive(Deserialize, Default)]
struct DetailForm {
    #[serde(rename = "type")]
    event_type: Option<String>,
    from: Option<String>,
    to: Option<String>,
    /// Exclusive log position. The next page starts after the last row shown.
    after: Option<u64>,
    /// Time travel: show the state replayed to this version.
    at: Option<u64>,
}

async fn stream_detail<S: Store>(
    State(rt): State<Shared<S>>,
    Path((aggregate, id)): Path<(String, String)>,
    Query(form): Query<DetailForm>,
) -> Response {
    let Some(model) = rt.catalog().aggregate(&aggregate).cloned() else {
        return not_found(format!("no aggregate named `{aggregate}`"));
    };
    let (state, version_from_state) = match model.persistence {
        Persistence::StateStored => match rt.store().load_state(&aggregate, &id).await {
            Ok(Some((version, state))) => (Some(state), version),
            Ok(None) => (None, 0),
            Err(error) => return store_down(error),
        },
        Persistence::EventSourced => (None, 0),
    };
    let filter = LogFilter {
        after_position: form.after.unwrap_or(0),
        aggregate: Some(aggregate.clone()),
        stream_id: Some(id.clone()),
        event_type: blank(form.event_type.clone()),
        since_ms: form.from.as_deref().and_then(parse_time),
        until_ms: form.to.as_deref().and_then(parse_time),
        limit: PAGE + 1,
        ..LogFilter::default()
    };
    let events = match rt.store().read_filtered(&filter).await {
        Ok(events) => events,
        Err(error) => return store_down(error),
    };
    let more = events.len() > PAGE as usize;
    let events: Vec<_> = events.into_iter().take(PAGE as usize).collect();
    // A state row already has the version. An event-sourced stream reads that one id.
    let version = if version_from_state > 0 {
        version_from_state
    } else {
        match rt.store().stream_version(&aggregate, &id).await {
            Ok(version) => version,
            Err(error) => return store_down(error),
        }
    };
    let waiting = rt.store().gap_wait().map(|(position, waited)| {
        (
            position,
            u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
        )
    });
    let preserved = view::preserved(&[
        ("type", form.event_type.as_deref().unwrap_or("")),
        ("from", form.from.as_deref().unwrap_or("")),
        ("to", form.to.as_deref().unwrap_or("")),
    ]);
    let base = format!(
        "/_triad/x/streams/{}/{}",
        view::enc(&aggregate),
        view::enc(&id)
    );
    let more_href = more.then(|| {
        let after = events
            .last()
            .map(|event| event.position)
            .unwrap_or(filter.after_position);
        view::with_param(&base, &preserved, "after", &after.to_string())
    });
    let kinds: Vec<String> = model
        .events
        .iter()
        .map(|event| event.name.clone())
        .collect();
    let persistence = match model.persistence {
        Persistence::EventSourced => "event sourced",
        Persistence::StateStored => "state stored",
    };
    let replayed = match form.at {
        Some(at) => Some(
            rt.state_at(&aggregate, &id, at.min(version))
                .await
                .map_err(|error| error.to_string()),
        ),
        None => None,
    };
    let travel = replayed.as_ref().map(|result| match result {
        Ok(at) => view::Travel {
            at: at.version,
            state: Ok(&at.state),
            event_type: at.event.as_ref().map(|event| event.event_type.as_str()),
        },
        Err(error) => view::Travel {
            at: form.at.unwrap_or(0).min(version),
            state: Err(error.as_str()),
            event_type: None,
        },
    });
    view::stream_detail(&view::StreamDetail {
        aggregate: &aggregate,
        id: &id,
        persistence,
        state: state.as_ref(),
        version,
        events: &events,
        event_types: &kinds,
        selected_type: form.event_type.as_deref().unwrap_or(""),
        from: form.from.as_deref().unwrap_or(""),
        to: form.to.as_deref().unwrap_or(""),
        more_href: more_href.as_deref(),
        waiting,
        travel,
    })
    .into_response()
}

async fn queries_home<S: Store>(State(rt): State<Shared<S>>) -> impl IntoResponse {
    view::queries_home(rt.catalog())
}

async fn query_page<S: Store>(
    State(rt): State<Shared<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Query(raw): Query<HashMap<String, String>>,
    mounted: Arc<Vec<MountedQuery>>,
) -> Response {
    let Some(model) = rt
        .catalog()
        .queries
        .iter()
        .find(|query| query.name == name)
        .cloned()
    else {
        return not_found(format!("no query named `{name}`"));
    };
    let pick_q = raw.get("pick_q").cloned().unwrap_or_default();
    let mut fields = Vec::new();
    for param in &model.params {
        let value = raw.get(param.name.as_str()).cloned().unwrap_or_default();
        let options = match picker_for(rt.catalog(), &model, &param.name) {
            Picker::Text => Vec::new(),
            Picker::Ids {
                aggregates,
                projection,
            } => match choice_ids(rt.store(), &aggregates, projection.as_ref(), &pick_q).await {
                Ok(ids) => ids,
                Err(error) => return store_down(error),
            },
        };
        fields.push(view::ParamField {
            name: param.name.clone(),
            doc: param.doc.clone(),
            required: param.required,
            value,
            options,
            kind: view::ParamKind::of(&param.schema),
            label: view::param_label(param),
        });
    }
    // The field values above borrow `raw` and `model`. Build the result first so the
    // borrows below are independent.
    let ready = model
        .params
        .iter()
        .filter(|param| param.required)
        .all(|param| {
            raw.get(param.name.as_str())
                .is_some_and(|value| !value.is_empty())
        });
    let asked = raw.keys().any(|key| key != "pick_q");
    let result = if ready && asked {
        Some(run_declared(&rt, &name, &model.route, &raw, &headers, &mounted).await)
    } else {
        None
    };
    let result_ref = result.as_ref();
    view::query_page(
        &model.name,
        &model.doc,
        &model.route,
        mounted.iter().any(|query| query.name == name),
        &fields,
        &pick_q,
        result_ref,
    )
    .into_response()
}

enum Picker {
    Text,
    Ids {
        aggregates: Vec<String>,
        projection: Option<(String, u32)>,
    },
}

fn picker_for(catalog: &Catalog, query: &triad_core::QueryModel, param: &str) -> Picker {
    // A declared `param_id_of` wins over every guess below.
    if let Some(aggregate) = query
        .params
        .iter()
        .find(|candidate| candidate.name == param)
        .and_then(|candidate| candidate.id_of.as_ref())
        .filter(|aggregate| catalog.aggregate(aggregate).is_some())
    {
        return Picker::Ids {
            aggregates: vec![aggregate.clone()],
            projection: None,
        };
    }
    let placeholders = placeholders(&query.route);
    let key =
        query.by_key && (placeholders.iter().any(|name| name == param) || query.params.len() == 1);
    if key {
        let version = catalog
            .projections
            .iter()
            .find(|model| model.name == query.projection)
            .map(|model| model.version)
            .unwrap_or(1);
        return Picker::Ids {
            aggregates: aggregates_for(catalog, &query.projection),
            projection: Some((query.projection.clone(), version)),
        };
    }
    for aggregate in &catalog.aggregates {
        let snake = snake(&aggregate.name);
        if param == format!("{snake}_id") || param.eq_ignore_ascii_case(&aggregate.name) {
            return Picker::Ids {
                aggregates: vec![aggregate.name.clone()],
                projection: None,
            };
        }
    }
    Picker::Text
}

fn aggregates_for(catalog: &Catalog, projection: &str) -> Vec<String> {
    let Some(model) = catalog
        .projections
        .iter()
        .find(|model| model.name == projection)
    else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for read in &model.reads {
        let name = read.split('.').next().unwrap_or(read);
        if !names.iter().any(|have: &String| have == name) {
            names.push(name.to_owned());
        }
    }
    names
}

async fn choice_ids<S: Store>(
    store: &S,
    aggregates: &[String],
    projection: Option<&(String, u32)>,
    search: &str,
) -> Result<Vec<String>, StoreError> {
    let mut ids = Vec::new();
    for aggregate in aggregates {
        let mut query = StreamQuery::new(aggregate);
        query.search = search.to_owned();
        query.limit = 200;
        for summary in store.list_streams(&query).await? {
            if !ids.contains(&summary.id) {
                ids.push(summary.id);
            }
        }
    }
    if let Some((name, version)) = projection {
        let rows = store
            .projection_rows_page(&ProjectionRowsQuery {
                name: name.clone(),
                version: *version,
                table: None,
                search: search.to_owned(),
                after_key: String::new(),
                limit: 200,
            })
            .await
            .unwrap_or_default();
        for (key, _) in rows {
            if !ids.contains(&key) {
                ids.push(key);
            }
        }
    }
    ids.sort();
    ids.dedup();
    Ok(ids)
}

async fn run_declared<S: Store>(
    rt: &Shared<S>,
    name: &str,
    route: &str,
    raw: &HashMap<String, String>,
    headers: &HeaderMap,
    mounted: &[MountedQuery],
) -> (view::StatusLine, Value) {
    let mut params = Map::new();
    for (key, value) in raw {
        if key == "pick_q" || value.is_empty() {
            continue;
        }
        params.insert(key.clone(), Value::String(value.clone()));
    }
    let url = apply_route(route, raw);
    let outcome = if let Some(query) = mounted.iter().find(|query| query.name == name) {
        match (query.authorize)(headers).and_then(|_| (query.scope)(headers, &mut params)) {
            Ok(()) => rt
                .query(name, &Value::Object(params))
                .await
                .map_err(query_problem),
            Err(problem) => Err(problem),
        }
    } else {
        run_unmounted(rt, name, headers, &mut params).await
    };
    match outcome {
        Ok(body) => (
            view::StatusLine {
                url,
                code: 200,
                ok: true,
            },
            body,
        ),
        Err(problem) => (
            view::StatusLine {
                url,
                code: problem.status.as_u16(),
                ok: false,
            },
            json!({ "code": problem.code, "detail": problem.detail }),
        ),
    }
}

async fn run_unmounted<S: Store>(
    rt: &Shared<S>,
    name: &str,
    headers: &HeaderMap,
    params: &mut Map<String, Value>,
) -> Result<Value, Problem> {
    if let Some(declaration) = rt.queries().iter().find(|query| query.name() == name) {
        if let Some(hook) = declaration.authorize_hook() {
            hook(&api::header_view(headers)).map_err(|failure| {
                Problem::new(
                    StatusCode::from_u16(failure.status).unwrap_or(StatusCode::UNAUTHORIZED),
                    "triad.unauthorized",
                    failure.detail,
                )
            })?;
        }
        if let Some(hook) = declaration.scope_hook() {
            hook(&api::header_view(headers), params).map_err(|failure| {
                Problem::new(
                    StatusCode::from_u16(failure.status).unwrap_or(StatusCode::BAD_REQUEST),
                    "triad.unauthorized",
                    failure.detail,
                )
            })?;
        }
    }
    rt.query(name, &Value::Object(params.clone()))
        .await
        .map_err(|error| Problem::new(StatusCode::BAD_REQUEST, "triad.query", error.to_string()))
}

fn apply_route(route: &str, raw: &HashMap<String, String>) -> String {
    let mut path = route.to_owned();
    let mut extra = Vec::new();
    let mut keys: Vec<_> = raw.keys().filter(|key| key.as_str() != "pick_q").collect();
    keys.sort();
    for key in keys {
        let value = &raw[key];
        if value.is_empty() {
            continue;
        }
        let token = format!("{{{key}}}");
        if path.contains(&token) {
            path = path.replace(&token, &view::enc(value));
        } else {
            extra.push(format!("{}={}", view::enc(key), view::enc(value)));
        }
    }
    if extra.is_empty() {
        path
    } else {
        format!("{path}?{}", extra.join("&"))
    }
}

async fn projections_page<S: Store>(State(rt): State<Shared<S>>) -> Response {
    match projection_status(&rt).await {
        Ok(rows) => view::projections_page(&rows).into_response(),
        Err(error) => store_down(error),
    }
}

async fn projection_status<S: Store>(rt: &Shared<S>) -> Result<Vec<Value>, StoreError> {
    if !rt.store().projections_enabled() {
        return Ok(Vec::new());
    }
    let head = rt.store().log_head().await?;
    let metas = rt.store().projection_statuses().await?;
    let mut body = Vec::new();
    for meta in &metas {
        let aside = rt
            .store()
            .projection_aside(&meta.name, meta.version)
            .await
            .unwrap_or_default();
        let code = rt
            .catalog()
            .projections
            .iter()
            .find(|projection| projection.name == meta.name)
            .map(|projection| projection.version);
        let named: Vec<_> = metas
            .iter()
            .filter(|other| other.name == meta.name)
            .cloned()
            .collect();
        let stale = code
            .map(|version| triad_runtime::older_versions(version, &named))
            .unwrap_or_default();
        body.push(json!({
            "name": meta.name,
            "version": meta.version,
            "active": meta.active,
            "position": meta.position,
            "lag": head.saturating_sub(meta.position),
            "holder": meta.holder,
            "stale_versions": stale,
            "set_aside": aside.iter().filter(|event| event.status != triad_runtime::AsideStatus::Dropped).map(|event| json!({
                "position": event.position,
                "stream_id": event.stream_id,
                "event_type": event.event_type,
                "status": event.status.as_str(),
                "message": event.message,
            })).collect::<Vec<_>>(),
        }));
    }
    Ok(body)
}

async fn projection_rows<S: Store>(
    State(rt): State<Shared<S>>,
    Path(name): Path<String>,
    Query(form): Query<PageForm>,
) -> Response {
    let Some(model) = rt
        .catalog()
        .projections
        .iter()
        .find(|projection| projection.name == name)
        .cloned()
    else {
        return not_found(format!("no projection named `{name}`"));
    };
    let search = form.q.unwrap_or_default();
    let rows = match rt
        .store()
        .projection_rows_page(&ProjectionRowsQuery {
            name: name.clone(),
            version: model.version,
            table: model.storage_table().map(str::to_owned),
            search: search.clone(),
            after_key: form.after.unwrap_or_default(),
            limit: PAGE + 1,
        })
        .await
    {
        Ok(rows) => rows,
        Err(error) => return store_down(error),
    };
    let more = rows.len() > PAGE as usize;
    let rows: Vec<_> = rows.into_iter().take(PAGE as usize).collect();
    let aggregates = aggregates_for(rt.catalog(), &name);
    let aggregate = if aggregates.len() == 1 {
        Some(aggregates[0].as_str())
    } else {
        None
    };
    view::projection_rows_page(&name, model.version, &search, aggregate, &rows, more)
        .into_response()
}

#[derive(Deserialize, Default)]
struct LogForm {
    after: Option<u64>,
    #[serde(rename = "type")]
    event_type: Option<String>,
    aggregate: Option<String>,
    stream: Option<String>,
    actor: Option<String>,
    tenant: Option<String>,
    process: Option<String>,
    q: Option<String>,
    from: Option<String>,
    to: Option<String>,
    tail: Option<String>,
}

async fn log_page<S: Store>(state: State<Shared<S>>, query: Query<LogForm>) -> Response {
    render_log(state, query, false).await
}

async fn events_page<S: Store>(state: State<Shared<S>>, query: Query<LogForm>) -> Response {
    render_log(state, query, true).await
}

async fn render_log<S: Store>(
    State(rt): State<Shared<S>>,
    Query(form): Query<LogForm>,
    feed: bool,
) -> Response {
    let action = if feed {
        "/_triad/x/events"
    } else {
        "/_triad/x/log"
    };
    // A process name is an actor (`process:{name}`). When both filters are set, the process
    // is the one that is applied, and the actor select is left unset.
    let process_wins = blank(form.process.clone()).is_some();
    let actor = if process_wins {
        form.process
            .as_ref()
            .map(|process| format!("process:{process}"))
    } else {
        blank(form.actor.clone())
    };
    let shown_actor = if process_wins {
        ""
    } else {
        form.actor.as_deref().unwrap_or("")
    };
    let filter = LogFilter {
        after_position: form.after.unwrap_or(0),
        limit: PAGE + 1,
        aggregate: blank(form.aggregate.clone()),
        stream_id: blank(form.stream.clone()),
        event_type: blank(form.event_type.clone()),
        actor,
        tenant: blank(form.tenant.clone()),
        search: blank(form.q.clone()),
        since_ms: form.from.as_deref().and_then(parse_time),
        until_ms: form.to.as_deref().and_then(parse_time),
        ..LogFilter::default()
    };
    let records = match rt.store().read_filtered(&filter).await {
        Ok(records) => records,
        Err(error) => return store_down(error),
    };
    let more = records.len() > PAGE as usize;
    let records: Vec<_> = records.into_iter().take(PAGE as usize).collect();
    let mut chart_filter = filter.clone();
    chart_filter.after_position = 0;
    chart_filter.limit = 0;
    let chart = match rt.store().log_histogram(&chart_filter, 24).await {
        Ok(chart) => chart,
        Err(error) => return store_down(error),
    };
    let facets = match rt.store().log_facets().await {
        Ok(facets) => facets,
        Err(error) => return store_down(error),
    };
    let head = rt.store().log_head().await.unwrap_or(0);
    let waiting = rt.store().gap_wait().map(|(position, waited)| {
        (
            position,
            u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
        )
    });
    let lag = head.saturating_sub(
        records
            .last()
            .map(|record| record.position)
            .unwrap_or(filter.after_position),
    );
    let streams = if let Some(aggregate) = filter.aggregate.clone() {
        let mut query = StreamQuery::new(aggregate);
        query.limit = 200;
        rt.store()
            .list_streams(&query)
            .await
            .map(|rows| rows.into_iter().map(|row| row.id).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let preserved = view::preserved(&[
        ("type", form.event_type.as_deref().unwrap_or("")),
        ("aggregate", form.aggregate.as_deref().unwrap_or("")),
        ("stream", form.stream.as_deref().unwrap_or("")),
        ("actor", shown_actor),
        ("tenant", form.tenant.as_deref().unwrap_or("")),
        ("process", form.process.as_deref().unwrap_or("")),
        ("q", form.q.as_deref().unwrap_or("")),
        ("from", form.from.as_deref().unwrap_or("")),
        ("to", form.to.as_deref().unwrap_or("")),
    ]);
    let after = records
        .last()
        .map(|record| record.position)
        .unwrap_or(filter.after_position);
    let more_href = more.then(|| view::with_param(action, &preserved, "after", &after.to_string()));
    let tail = form.tail.as_deref() == Some("1");
    let mut tail_query = preserved.trim_start_matches('?').to_owned();
    if !tail_query.is_empty() {
        tail_query.push('&');
    }
    tail_query.push_str(&format!("after={after}"));
    let sse = format!("/_triad/x/log/tail?{tail_query}");
    let tail_href = if tail {
        sse.clone()
    } else {
        let mut live = preserved.clone();
        if live.is_empty() {
            live.push_str("?tail=1");
        } else {
            live.push_str("&tail=1");
        }
        format!("{action}{live}")
    };
    let processes: Vec<String> = facets
        .actors
        .iter()
        .filter_map(|actor| actor.strip_prefix("process:").map(str::to_owned))
        .collect();
    let kinds = event_types(rt.catalog());
    let aggregate_names: Vec<String> = rt
        .catalog()
        .aggregates
        .iter()
        .map(|aggregate| aggregate.name.clone())
        .collect();
    let view = view::LogView {
        title: if feed { "Events" } else { "Log" },
        active: if feed { "events" } else { "log" },
        action,
        feed,
        head,
        lag,
        waiting,
        event_types: &kinds,
        aggregates: &aggregate_names,
        streams: &streams,
        actors: &facets.actors,
        tenants: &facets.tenants,
        processes: &processes,
        selected_type: form.event_type.as_deref().unwrap_or(""),
        selected_aggregate: form.aggregate.as_deref().unwrap_or(""),
        selected_stream: form.stream.as_deref().unwrap_or(""),
        selected_actor: shown_actor,
        selected_tenant: form.tenant.as_deref().unwrap_or(""),
        selected_process: form.process.as_deref().unwrap_or(""),
        search: form.q.as_deref().unwrap_or(""),
        from: form.from.as_deref().unwrap_or(""),
        to: form.to.as_deref().unwrap_or(""),
        histogram: &chart.buckets,
        truncated_chart: chart.truncated,
        records: &records,
        more_href,
        tail,
        tail_href,
        preserved,
    };
    // LogView holds references into locals. The markup is built before they drop.
    view::log_page(&view).into_response()
}

async fn log_tail<S: Store + 'static>(
    State(rt): State<Shared<S>>,
    Query(form): Query<LogForm>,
) -> Response {
    let Some(permit) = TailPermit::try_acquire() else {
        return tail_limited();
    };
    let actor = if let Some(process) = blank(form.process.clone()) {
        Some(format!("process:{process}"))
    } else {
        blank(form.actor.clone())
    };
    let filter = LogFilter {
        after_position: form.after.unwrap_or(0),
        limit: PAGE,
        aggregate: blank(form.aggregate.clone()),
        stream_id: blank(form.stream.clone()),
        event_type: blank(form.event_type.clone()),
        actor,
        tenant: blank(form.tenant.clone()),
        search: blank(form.q.clone()),
        since_ms: form.from.as_deref().and_then(parse_time),
        until_ms: form.to.as_deref().and_then(parse_time),
        ..LogFilter::default()
    };
    let changes = rt.store().changes();
    let body = futures_util::stream::unfold(
        TailPoll {
            rt,
            filter,
            changes,
            first: true,
            idle_since: Instant::now(),
            permit: Some(permit),
            closing: false,
        },
        |mut poll| async move {
            if poll.closing {
                return None;
            }
            if !poll.first {
                if let Some(rx) = poll.changes.as_mut() {
                    tokio::select! {
                        _ = rx.changed() => {}
                        () = tokio::time::sleep(TAIL_KEEPALIVE) => {}
                    }
                } else {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
            poll.first = false;
            let Ok(rows) = poll.rt.store().read_filtered(&poll.filter).await else {
                return None;
            };
            if rows.is_empty() && poll.idle_since.elapsed() >= TAIL_QUIET {
                poll.closing = true;
                drop(poll.permit.take());
                return Some((Ok(Bytes::from(tail_retry("tail idle"))), poll));
            }
            if let Some(last) = rows.last() {
                poll.filter.after_position = last.position;
                poll.idle_since = Instant::now();
            }
            let bytes = if rows.is_empty() {
                Bytes::from_static(b": keep-alive\n\n")
            } else {
                Bytes::from(patch_append(&view::log_rows(&rows).into_string()))
            };
            Some((Ok::<_, Infallible>(bytes), poll))
        },
    );
    sse(Body::from_stream(body))
}

struct TailPoll<S> {
    rt: Shared<S>,
    filter: LogFilter,
    changes: Option<tokio::sync::watch::Receiver<u64>>,
    first: bool,
    idle_since: Instant,
    permit: Option<TailPermit>,
    closing: bool,
}

fn tail_limited() -> Response {
    sse(Body::from(tail_retry("tail cap reached")))
}

fn tail_retry(reason: &str) -> String {
    format!("retry: {TAIL_RETRY_MS}\n: {reason}\n\n")
}

fn sse(body: Body) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    (StatusCode::OK, headers, body).into_response()
}

fn patch_append(html: &str) -> String {
    let mut out = String::from(
        "event: datastar-patch-elements\ndata: selector #log-rows\ndata: mode append\n",
    );
    for line in html.lines() {
        out.push_str("data: elements ");
        out.push_str(line);
        out.push('\n');
    }
    if html.is_empty() {
        out.push_str("data: elements \n");
    }
    out.push('\n');
    out
}

async fn trace_home<S: Store>(State(rt): State<Shared<S>>) -> Response {
    let filter = LogFilter {
        limit: 30,
        ..LogFilter::default()
    };
    let mut records = match rt.store().read_filtered(&filter).await {
        Ok(records) => records,
        Err(error) => return store_down(error),
    };
    records.reverse();
    view::trace_home(&records).into_response()
}

async fn trace_page<S: Store>(
    State(rt): State<Shared<S>>,
    Path(position): Path<u64>,
    Query(query): Query<api::TraceQuery>,
) -> Response {
    match api::trace_value(&rt, position, query.from).await {
        Ok(body) => view::trace_page(&body).into_response(),
        Err(problem) => (problem.status, view::missing(&problem.detail)).into_response(),
    }
}

async fn event_page<S: Store>(State(rt): State<Shared<S>>, Path(id): Path<String>) -> Response {
    let record = match api::log_by_event(rt.store(), &id).await {
        Ok(Some(record)) => record,
        Ok(None) => return not_found(format!("no event `{id}`")),
        Err(error) => return store_down(error),
    };
    let caused = match api::log_caused_by(rt.store(), &id).await {
        Ok(caused) => caused,
        Err(error) => return store_down(error),
    };
    let note = api::trace_value(&rt, record.position, 0)
        .await
        .unwrap_or(Value::Null);
    view::event_page(&record, &caused, &note).into_response()
}

#[derive(Deserialize, Default)]
struct AfterForm {
    /// Exclusive log position. The next page starts after the last row shown.
    after: Option<u64>,
}

async fn correlation_page<S: Store>(
    State(rt): State<Shared<S>>,
    Path(id): Path<String>,
    Query(form): Query<AfterForm>,
) -> Response {
    let after = form.after.unwrap_or(0);
    let records = match rt
        .store()
        .read_filtered(&LogFilter {
            after_position: after,
            correlation_id: Some(id.clone()),
            limit: PAGE + 1,
            ..LogFilter::default()
        })
        .await
    {
        Ok(records) => records,
        Err(error) => return store_down(error),
    };
    let more = records.len() > PAGE as usize;
    let records: Vec<_> = records.into_iter().take(PAGE as usize).collect();
    let next = more
        .then(|| records.last().map(|record| record.position))
        .flatten()
        .map(|last| format!("/_triad/x/correlation/{}?after={last}", view::enc(&id)));
    view::correlation_page(&id, &records, next.as_deref()).into_response()
}

#[derive(Deserialize, Default)]
struct FindForm {
    q: Option<String>,
}

async fn find_page<S: Store>(
    State(rt): State<Shared<S>>,
    Query(form): Query<FindForm>,
) -> Response {
    let q = form.q.unwrap_or_default();
    let q = q.trim();
    if q.is_empty() {
        return Redirect::to("/_triad/x/streams").into_response();
    }
    if let Ok(position) = q.parse::<u64>() {
        match api::log_at(rt.store(), position).await {
            Ok(Some(_)) => {
                return Redirect::to(&format!("/_triad/x/trace/{position}")).into_response();
            }
            Ok(None) => {}
            Err(error) => return store_down(error),
        }
    }
    match api::log_by_event(rt.store(), q).await {
        Ok(Some(_)) => {
            return Redirect::to(&format!("/_triad/x/event/{}", view::enc(q))).into_response();
        }
        Ok(None) => {}
        Err(error) => return store_down(error),
    }
    match rt
        .store()
        .read_filtered(&LogFilter {
            correlation_id: Some(q.to_owned()),
            limit: 1,
            ..LogFilter::default()
        })
        .await
    {
        Ok(rows) if !rows.is_empty() => {
            return Redirect::to(&format!("/_triad/x/correlation/{}", view::enc(q)))
                .into_response();
        }
        Ok(_) => {}
        Err(error) => return store_down(error),
    }
    let mut hits = Vec::new();
    for aggregate in &rt.catalog().aggregates {
        let mut query = StreamQuery::new(&aggregate.name);
        query.search = q.to_owned();
        query.limit = 20;
        let rows = match rt.store().list_streams(&query).await {
            Ok(rows) => rows,
            Err(error) => return store_down(error),
        };
        for row in rows {
            if row.id == q {
                return Redirect::to(&view::stream_href(&aggregate.name, &row.id)).into_response();
            }
            hits.push((
                format!("{} / {}", aggregate.name, row.id),
                view::stream_href(&aggregate.name, &row.id),
            ));
        }
    }
    if hits.len() == 1 {
        return Redirect::to(&hits[0].1).into_response();
    }
    view::find_page(q, &hits).into_response()
}

#[derive(Deserialize, Default)]
struct TryForm {
    id: Option<String>,
}

async fn try_page<S: Store>(
    State(rt): State<Shared<S>>,
    Path((aggregate, command)): Path<(String, String)>,
    Query(form): Query<TryForm>,
    mounted: Arc<Vec<(String, String)>>,
) -> Response {
    if rt.catalog().aggregate(&aggregate).is_none() {
        return not_found(format!("no aggregate named `{aggregate}`"));
    }
    let mut query = StreamQuery::new(&aggregate);
    query.limit = page_limit(500);
    let ids = match rt.store().list_streams(&query).await {
        Ok(rows) => rows.into_iter().map(|row| row.id).collect::<Vec<_>>(),
        Err(error) => return store_down(error),
    };
    let selected = form.id.unwrap_or_default();
    let base = mounted
        .iter()
        .find(|(name, _)| name == &aggregate)
        .map(|(_, base)| base.as_str())
        .unwrap_or("");
    let route = format!("POST {base}/{{id}}/commands");
    view::try_page(&aggregate, &command, &ids, &selected, &route).into_response()
}

#[derive(Deserialize)]
struct IdsForm {
    aggregate: String,
    q: Option<String>,
}

async fn ids_json<S: Store>(State(rt): State<Shared<S>>, Query(form): Query<IdsForm>) -> Response {
    let mut query = StreamQuery::new(&form.aggregate);
    query.search = form.q.unwrap_or_default();
    query.limit = page_limit(500);
    match rt.store().list_streams(&query).await {
        Ok(rows) => Json(json!({
            "ids": rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
        }))
        .into_response(),
        Err(error) => store_down(error),
    }
}

fn event_types(catalog: &Catalog) -> Vec<String> {
    let mut names = Vec::new();
    for aggregate in &catalog.aggregates {
        for event in &aggregate.events {
            if !names.contains(&event.name) {
                names.push(event.name.clone());
            }
        }
    }
    names.sort();
    names
}

fn placeholders(route: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = route;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((name, next)) = after.split_once('}') else {
            break;
        };
        names.push(name.to_owned());
        rest = next;
    }
    names
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (index, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && index > 0 {
            out.push('_');
        }
        out.extend(ch.to_lowercase());
    }
    out
}

fn blank(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

fn parse_time(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(ms) = value.parse::<i64>() {
        return Some(ms);
    }
    let (date, time) = value.split_once(['T', ' ']).unwrap_or((value, "00:00"));
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    let mut clock = time.split(':');
    let hour: u64 = clock.next().unwrap_or("0").parse().ok()?;
    let minute: u64 = clock.next().unwrap_or("0").parse().ok()?;
    let second: u64 = clock
        .next()
        .unwrap_or("0")
        .trim_end_matches('Z')
        .parse()
        .unwrap_or(0);
    let days = days_from_civil(year, month, day)?;
    Some(
        days.saturating_mul(86_400_000)
            + i64::try_from((hour * 3600 + minute * 60 + second) * 1000).unwrap_or(0),
    )
}

fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = (year - era * 400) as u64;
    let mp = if month > 2 {
        month as u64 - 3
    } else {
        month as u64 + 9
    };
    let doy = (153 * mp + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe as i64) - 719_468)
}

fn query_problem(error: triad_runtime::QueryExecError) -> Problem {
    use triad_runtime::QueryExecError;
    match error {
        QueryExecError::NotFound => {
            Problem::new(StatusCode::NOT_FOUND, "triad.not_found", error.to_string())
        }
        QueryExecError::Unknown(missing) => Problem::new(
            StatusCode::NOT_FOUND,
            "triad.not_found",
            format!("no query named `{missing}`"),
        ),
        QueryExecError::Rebuilding { .. } => Problem::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.projection_rebuilding",
            error.to_string(),
        ),
        QueryExecError::Message(message) => {
            Problem::new(StatusCode::BAD_REQUEST, "triad.query", message)
        }
        QueryExecError::Projection(error) => Problem::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "triad.store_unavailable",
            error.to_string(),
        ),
    }
}

fn not_found(detail: String) -> Response {
    (StatusCode::NOT_FOUND, view::missing(&detail)).into_response()
}

fn store_down(error: StoreError) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        view::problem_page(503, &error.to_string()),
    )
        .into_response()
}
