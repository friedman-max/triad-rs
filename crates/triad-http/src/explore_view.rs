//! Maud pages for the dev dashboard explorer. Every view is a URL.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;
use triad_core::catalog::Catalog;
use triad_runtime::{LogBucket, LogRecord, StreamSummary};

use crate::shell::{Crumb, SHELL_CSS, Tabs, explorer_shell};

const STYLE: &str = r#"
:root { color-scheme: light dark; --fg:#1d1d1f; --muted:#6e6e73; --bg:#fff; --panel:#f5f5f7;
  --line:#d2d2d7; --accent:#0a66c2; --ok:#1a7f37; --err:#cf222e; }
@media (prefers-color-scheme: dark) {
  :root { --fg:#e6e6e6; --muted:#9a9aa0; --bg:#161618; --panel:#202024; --line:#3a3a40;
    --accent:#58a6ff; --ok:#3fb950; --err:#f85149; }
}
* { box-sizing: border-box; }
body { margin:0; font:14px/1.45 system-ui,sans-serif; color:var(--fg); background:var(--bg); }
main { padding:1rem 1.25rem 2rem; }
h2 { margin:0 0 .25rem; font-size:1.15rem; }
p.doc, .doc { color:var(--muted); }
table { border-collapse:collapse; width:100%; }
th, td { text-align:left; vertical-align:top; padding:.35rem .5rem; border-bottom:1px solid var(--line); }
th { font-weight:600; color:var(--muted); font-size:.8rem; }
code, pre, input, select, textarea { font:12.5px/1.4 ui-monospace,SFMono-Regular,Menlo,monospace; }
pre { margin:0; white-space:pre-wrap; word-break:break-word; }
a { color:var(--accent); }
.row { display:flex; gap:.5rem; align-items:center; flex-wrap:wrap; margin:.4rem 0; }
input, select, textarea { background:var(--bg); color:var(--fg); border:1px solid var(--line);
  border-radius:6px; padding:.35rem .5rem; }
button, .go { background:var(--accent); color:#fff; border:0; border-radius:6px; padding:.4rem .8rem;
  cursor:pointer; font:inherit; text-decoration:none; display:inline-block; }
.chip { display:inline-block; padding:0 .4rem; margin:0 .2rem .2rem 0; border-radius:999px;
  border:1px solid var(--line); font-size:.78rem; text-decoration:none; color:inherit; }
.chip.on { border-color:var(--accent); color:var(--accent); }
.out { margin-top:.5rem; padding:.5rem; border-radius:6px; background:var(--panel); }
.out.bad { outline:1px solid var(--err); }
details > summary { cursor:pointer; color:var(--accent); }
.hist { display:flex; align-items:flex-end; gap:2px; height:4.5rem; margin:.5rem 0 1rem; }
.hist a, .hist span { flex:1 1 0; min-width:0; display:block; }
.hist a { background:var(--accent); min-height:2px; border-radius:2px 2px 0 0; }
.hist a.solo { flex:0 0 2rem; max-width:2rem; }
.tree { list-style:none; padding:0; margin:0; }
.tree li { border-left:2px solid var(--line); padding:.35rem 0 .35rem .75rem; }
.tree li.focus { border-left-color:var(--accent); background:var(--panel); }
.walkthrough { display:grid; gap:.75rem; margin:0 0 1.5rem; }
.walkthrough ol { list-style:decimal; padding-left:1.25rem; display:grid; gap:.85rem; margin:0; }
.walkthrough li h3 { font-size:1rem; margin:0; }
.walkthrough p { margin:.15rem 0; }
.tour-flow { margin:.25rem 0; --flow-box:var(--panel); --flow-line:var(--line); --flow-ink:var(--fg);
  --flow-muted:var(--muted); --flow-accent:var(--accent); --flow-on:#dbeafe; }
@media (prefers-color-scheme: dark) { .tour-flow { --flow-on:#1e3a8a; } }
"#;

/// A `/_triad/x` page: the explorer shell with `crumbs` after `Explorer`, then `body`.
pub fn page(title: &str, active: &str, crumbs: &[Crumb<'_>], body: Markup) -> Markup {
    document(title, active, &crate::chrome::current(), crumbs, body)
}

/// The explorer shell for an app's own page (Pawtrace's walkthrough), with the styles it needs.
///
/// It is the same header and `Explorer / ...` trail as `/_triad` and the `/_triad/x` pages, and
/// its tabs open the hash explorer. `crumbs` follow `Explorer`; the last one is this page.
#[must_use]
pub fn explorer_banner(
    active: &str,
    chrome: &crate::chrome::ExplorerChrome,
    crumbs: &[Crumb<'_>],
) -> Markup {
    html! {
        style {
            (PreEscaped(SHELL_CSS))
            (PreEscaped(crate::chrome::BANNER_CSS))
            (PreEscaped(crate::flow::CSS))
        }
        (explorer_shell(active, Tabs::Explorer, chrome, crumbs))
    }
}

/// The guide half of the walkthrough: the flow, and where this app's model sits on it.
#[must_use]
pub fn guide_body(catalog: &Catalog) -> Markup {
    guide_body_with(catalog, &[])
}

/// [`guide_body`] plus the JSON routes the dashboard mounted, so the request step can name them.
#[must_use]
pub fn guide_body_with(catalog: &Catalog, routes: &[(&str, &str)]) -> Markup {
    let picture = crate::flow::svg_with_id("guide-flow", &[]);
    html! {
        section class="walkthrough" id="guide" {
            h2 { "How this app works" }
            p class="doc" {
                "Every change in a triad-rs app takes the same path. A request becomes a typed command; "
                code { "decide" }
                " turns it into events; the events are appended to one log; and everything else (processes, read tables, queries, live pages) is fed from that log."
            }
            figure class="tour-flow" { (PreEscaped(picture)) }
            ol {
                @for stage in crate::flow::Stage::ALL {
                    li id=(format!("stage-{}", stage.id())) {
                        h3 { (stage.title()) }
                        p class="doc" { (stage.caption()) }
                        p { (stage.explain()) }
                        p class="doc" { "In this app: " (in_this_app(catalog, routes, stage)) }
                    }
                }
            }
        }
    }
}

pub fn guide_page(catalog: &Catalog, routes: &[(&str, &str)]) -> Markup {
    page(
        "Guide",
        "guide",
        &[("Guide", None)],
        html! {
            (guide_body_with(catalog, routes))
            section class="walkthrough" id="tour" {
                h2 { "Tour" }
                p class="doc" {
                    "This guide is the walkthrough. An app can add its own journeys at "
                    code { "/_triad/tour" }
                    "; this page then sends you there, and "
                    code { "/_triad#guide" }
                    " and "
                    code { "/_triad#tour" }
                    " open the same place."
                }
            }
        },
    )
}

fn document(
    title: &str,
    active: &str,
    chrome: &crate::chrome::ExplorerChrome,
    crumbs: &[Crumb<'_>],
    body: Markup,
) -> Markup {
    html! {
        (maud::DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                // The app's icon, when it serves one (`WebApp::favicon` does).
                link rel="icon" href="/favicon.ico";
                title { "triad · " (title) }
                style { (PreEscaped(STYLE)) (PreEscaped(SHELL_CSS)) (PreEscaped(crate::flow::CSS)) }
                script type="module" src="/_triad/datastar-1.0.4.js" {}
            }
            body {
                (explorer_shell(active, Tabs::Pages, chrome, crumbs))
                main { (body) }
            }
        }
    }
}

fn in_this_app(catalog: &Catalog, routes: &[(&str, &str)], stage: crate::flow::Stage) -> String {
    let aggregates = &catalog.aggregates;
    let commands: Vec<String> = aggregates
        .iter()
        .flat_map(|aggregate| {
            aggregate
                .commands
                .iter()
                .map(move |command| format!("{}.{}", aggregate.name, command.name))
        })
        .collect();
    let scenarios: usize = aggregates
        .iter()
        .map(|aggregate| aggregate.scenarios.len())
        .sum();
    let joined = |items: &[String]| -> String {
        const MAX: usize = 8;
        if items.len() <= MAX {
            items.join(", ")
        } else {
            format!("{} and {} more", items[..MAX].join(", "), items.len() - MAX)
        }
    };
    match stage {
        crate::flow::Stage::Request => {
            if routes.is_empty() {
                format!("{} aggregates", aggregates.len())
            } else {
                let json: Vec<String> = routes
                    .iter()
                    .map(|(name, base)| format!("{name} at {base}"))
                    .collect();
                let mounted: std::collections::BTreeSet<&str> =
                    routes.iter().map(|(name, _)| *name).collect();
                let rest: Vec<String> = aggregates
                    .iter()
                    .filter(|aggregate| !mounted.contains(aggregate.name.as_str()))
                    .map(|aggregate| aggregate.name.clone())
                    .collect();
                let mut text = format!("JSON: {}", joined(&json));
                if !rest.is_empty() {
                    text.push_str(&format!(". no JSON route: {}", joined(&rest)));
                }
                text
            }
        }
        crate::flow::Stage::Command => {
            format!("{} commands: {}", commands.len(), joined(&commands))
        }
        crate::flow::Stage::Decide => {
            format!("{scenarios} scenarios test decide with no server")
        }
        crate::flow::Stage::Log => "the Log and Trace tabs show each event in order".into(),
        crate::flow::Stage::Process => {
            let names: Vec<String> = catalog.processes.iter().map(|p| p.name.clone()).collect();
            format!("{} processes: {}", names.len(), joined(&names))
        }
        crate::flow::Stage::Projection => {
            let names: Vec<String> = catalog.projections.iter().map(|p| p.name.clone()).collect();
            format!("{} projections: {}", names.len(), joined(&names))
        }
        crate::flow::Stage::Read => {
            let names: Vec<String> = catalog
                .projections
                .iter()
                .map(|p| format!("{} ({})", p.name, p.storage))
                .collect();
            format!("rows: {}", joined(&names))
        }
        crate::flow::Stage::Query => {
            let names: Vec<String> = catalog.queries.iter().map(|q| q.name.clone()).collect();
            format!("{} queries: {}", names.len(), joined(&names))
        }
        crate::flow::Stage::Live => {
            let names: Vec<String> = catalog
                .queries
                .iter()
                .filter(|query| query.live)
                .map(|query| query.name.clone())
                .collect();
            if names.is_empty() {
                "no live queries; pages read once".into()
            } else {
                format!("{} live queries: {}", names.len(), joined(&names))
            }
        }
    }
}

pub fn streams_home(catalog: &Catalog) -> Markup {
    page(
        "Streams",
        "streams",
        &[("Streams", None)],
        html! {
            h2 { "Streams" }
            p class="doc" { "Pick an aggregate. Its streams are listed from the store; you do not type an id." }
            ul {
                @for aggregate in &catalog.aggregates {
                    li {
                        a href=(format!("/_triad/x/streams/{}", enc(&aggregate.name))) {
                            (aggregate.name)
                        }
                        " "
                        span class="doc" { (persistence_name(aggregate.persistence)) }
                    }
                }
            }
        },
    )
}

pub fn stream_list(aggregate: &str, search: &str, rows: &[StreamSummary], more: bool) -> Markup {
    let next = rows.last().map(|row| {
        format!(
            "/_triad/x/streams/{}?q={}&after={}",
            enc(aggregate),
            enc(search),
            enc(&row.id)
        )
    });
    page(
        aggregate,
        "streams",
        &[("Streams", Some("/_triad/x/streams")), (aggregate, None)],
        html! {
            h2 { (aggregate) }
            p class="doc" { "Id, version, last event and when it was recorded. Sorted by id." }
            form class="row" method="get" data-on:change="el.requestSubmit()" {
                input name="q" value=(search) placeholder="search ids" aria-label="Search stream ids";
                button { "Search" }
            }
            @if rows.is_empty() {
                p class="doc" { "No streams yet. Send a command from the app, then come back." }
            } @else {
                table {
                    thead { tr { th { "id" } th { "version" } th { "last event" } th { "updated" } th { "log" } } }
                    tbody {
                        @for row in rows {
                            tr {
                                td { a href=(stream_href(aggregate, &row.id)) { (row.id) } }
                                td { (row.version) }
                                td { (row.last_event.as_deref().unwrap_or("—")) }
                                td { (format_ms(row.updated_at_ms)) }
                                td {
                                    @if row.position > 0 {
                                        a href=(format!("/_triad/x/trace/{}", row.position)) { "#" (row.position) }
                                    }
                                }
                            }
                        }
                    }
                }
                @if more {
                    @if let Some(next) = next {
                        p { a href=(next) { "Next page" } }
                    }
                }
            }
        },
    )
}

pub struct StreamDetail<'a> {
    pub aggregate: &'a str,
    pub id: &'a str,
    pub persistence: &'a str,
    pub state: Option<&'a Value>,
    pub version: u64,
    pub events: &'a [LogRecord],
    pub event_types: &'a [String],
    pub selected_type: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub more_href: Option<&'a str>,
    /// Open log hole: position, and how long it has been noticed, in milliseconds.
    pub waiting: Option<(u64, u64)>,
    /// `?at=N` was asked for: the replayed state at that version.
    pub travel: Option<Travel<'a>>,
}

/// Time travel on a stream page: the state after the first `at` events.
pub struct Travel<'a> {
    pub at: u64,
    /// The replayed state, or why there is none.
    pub state: Result<&'a Value, &'a str>,
    /// The event type that moved the stream to `at`.
    pub event_type: Option<&'a str>,
}

fn travel_section(base: &str, version: u64, travel: Option<&Travel<'_>>) -> Markup {
    let Some(travel) = travel else {
        return html! {
            p {
                a href=(format!("{base}?at={version}")) { "Time travel" }
                span class="doc" { " — replay the state at any version (evolve is pure)." }
            }
        };
    };
    let at = travel.at;
    html! {
        h3 id="travel" { "State at version " (at) " of " (version) }
        form class="row" method="get" action=(base) data-on:change="el.requestSubmit()" {
            input type="range" name="at" min="0" max=(version) value=(at) aria-label="Version";
            button { "Replay" }
            @if at > 0 { a href=(format!("{base}?at={}", at - 1)) { "◀ version " (at - 1) } }
            @if at < version { " " a href=(format!("{base}?at={}", at + 1)) { "version " (at + 1) " ▶" } }
        }
        p class="doc" {
            @match travel.event_type {
                Some(kind) => { "After event " (at) ": " code { (kind) } }
                None => { "Before the first event: the initial state." }
            }
        }
        @match travel.state {
            Ok(state) => { pre class="travel-state" { (serde_json::to_string_pretty(state).unwrap_or_default()) } }
            Err(reason) => { p class="doc" { "No state: " (reason) } }
        }
    }
}

pub fn stream_detail(detail: &StreamDetail<'_>) -> Markup {
    let aggregate = detail.aggregate;
    let id = detail.id;
    let persistence = detail.persistence;
    let state = detail.state;
    let version = detail.version;
    let events = detail.events;
    let event_types = detail.event_types;
    let selected_type = detail.selected_type;
    let from = detail.from;
    let to = detail.to;
    let more_href = detail.more_href;
    let waiting = detail.waiting;
    let base = format!("/_triad/x/streams/{}/{}", enc(aggregate), enc(id));
    page(
        id,
        "streams",
        &[
            ("Streams", Some("/_triad/x/streams")),
            (
                aggregate,
                Some(&format!("/_triad/x/streams/{}", enc(aggregate))),
            ),
            (id, None),
        ],
        html! {
            h2 { (aggregate) " / " (id) }
            p class="doc" {
                (persistence) " · version " (version)
                @if let Some((position, waited_ms)) = waiting {
                    " · waiting at position " (position) " for " (waited_ms / 1000) "s"
                }
            }
            form class="row" method="get" action=(base) data-on:change="el.requestSubmit()" {
                select name="type" aria-label="Event type" {
                    option value="" selected[selected_type.is_empty()] { "every event type" }
                    @for kind in event_types {
                        option value=(kind) selected[*kind == selected_type] { (kind) }
                    }
                }
                input name="from" value=(from) placeholder="from" aria-label="From";
                input name="to" value=(to) placeholder="to" aria-label="To";
                button { "Filter" }
            }
            @if let Some(state) = state {
                h3 { "State" }
                (json_details("state row", state))
            }
            (travel_section(&base, version, detail.travel.as_ref()))
            h3 { "Events" }
            @if events.is_empty() {
                p class="doc" { "No events match." }
            } @else {
                (event_table(events))
            }
            @if let Some(more) = more_href {
                p { a href=(more) { "Next page" } }
            }
        },
    )
}

pub fn queries_home(catalog: &Catalog) -> Markup {
    page(
        "Queries",
        "queries",
        &[("Queries", None)],
        html! {
            h2 { "Queries" }
            p class="doc" { "Each query is declared. Parameters that are ids are a picker." }
            @if catalog.queries.is_empty() {
                p class="doc" { "This model has no queries." }
            } @else {
                ul {
                    @for query in &catalog.queries {
                        li {
                            a href=(format!("/_triad/x/queries/{}", enc(&query.name))) { (query.name) }
                            " "
                            code { (query.route) }
                            @for param in &query.params {
                                " " span class="doc" { (param.name) @if !param.required { "?" } ": " code { (param_label(param)) } }
                            }
                            @if !query.doc.is_empty() { span class="doc" { " — " (query.doc) } }
                        }
                    }
                }
            }
        },
    )
}

pub struct ParamField {
    pub name: String,
    pub doc: String,
    pub required: bool,
    pub value: String,
    pub options: Vec<String>,
    /// The input a typed parameter gets when it has no id picker.
    pub kind: ParamKind,
    /// The type as the catalog says it, for example `integer` or `id of Account`.
    pub label: String,
}

/// The input for a query parameter, from its JSON Schema.
#[derive(Debug, PartialEq)]
pub enum ParamKind {
    Text,
    Integer,
    Number,
    Boolean,
    /// A unit enum: the wire names.
    Choice(Vec<String>),
}

impl ParamKind {
    pub fn of(schema: &Value) -> Self {
        let choices: Vec<String> = match (schema.get("enum"), schema.get("oneOf")) {
            (Some(Value::Array(values)), _) => values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect(),
            (_, Some(Value::Array(variants))) => variants
                .iter()
                .filter_map(|variant| variant.get("const").and_then(Value::as_str))
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        if !choices.is_empty() {
            return Self::Choice(choices);
        }
        let kind = match schema.get("type") {
            Some(Value::String(kind)) => kind.as_str(),
            // `Option<u32>` is `["integer", "null"]`.
            Some(Value::Array(kinds)) => kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|kind| *kind != "null")
                .unwrap_or(""),
            _ => "",
        };
        match kind {
            "integer" => Self::Integer,
            "number" => Self::Number,
            "boolean" => Self::Boolean,
            _ => Self::Text,
        }
    }
}

/// How a parameter's type reads in the explorer: `id of Account`, `integer (uint32)`,
/// `one of open, closed`, or `text` when it is untyped.
pub fn param_label(param: &triad_core::query::QueryParamModel) -> String {
    if let Some(aggregate) = &param.id_of {
        return format!("id of {aggregate}");
    }
    match ParamKind::of(&param.schema) {
        ParamKind::Choice(choices) => format!("one of {}", choices.join(", ")),
        ParamKind::Text if param.schema.is_null() => "text".to_owned(),
        _ => {
            let kind = match param.schema.get("type") {
                Some(Value::String(kind)) => kind.clone(),
                Some(Value::Array(kinds)) => kinds
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|kind| *kind != "null")
                    .collect::<Vec<_>>()
                    .join(" or "),
                _ => "value".to_owned(),
            };
            match param.schema.get("format").and_then(Value::as_str) {
                Some(format) => format!("{kind} ({format})"),
                None => kind,
            }
        }
    }
}

fn param_input(field: &ParamField) -> Markup {
    let name = field.name.as_str();
    let value = field.value.as_str();
    let required = field.required;
    match &field.kind {
        ParamKind::Integer => {
            html! { input type="number" step="1" name=(name) value=(value) required[required]; }
        }
        ParamKind::Number => {
            html! { input type="number" step="any" name=(name) value=(value) required[required]; }
        }
        ParamKind::Boolean => html! {
            select name=(name) required[required] aria-label=(name) {
                option value="" { "—" }
                @for choice in ["true", "false"] {
                    option value=(choice) selected[choice == value] { (choice) }
                }
            }
        },
        ParamKind::Choice(choices) => html! {
            select name=(name) required[required] aria-label=(name) {
                option value="" { "pick " (name) }
                @for choice in choices {
                    option value=(choice) selected[*choice == value] { (choice) }
                }
            }
        },
        ParamKind::Text => html! { input name=(name) value=(value) required[required]; },
    }
}

pub fn query_page(
    name: &str,
    doc: &str,
    route: &str,
    mounted: bool,
    fields: &[ParamField],
    pick_q: &str,
    result: Option<&(StatusLine, Value)>,
) -> Markup {
    let action = format!("/_triad/x/queries/{}", enc(name));
    page(
        name,
        "queries",
        &[("Queries", Some("/_triad/x/queries")), (name, None)],
        html! {
            h2 { (name) }
            @if !doc.is_empty() { p class="doc" { (doc) } }
            p { code { "GET " (route) } }
            @if !mounted {
                p class="doc" { "This query is not mounted on the HTTP API. Run still calls the same authorize hook and query function the route would." }
            }
            form method="get" action=(action) {
                @if !pick_q.is_empty() || fields.iter().any(|field| !field.options.is_empty()) {
                    div class="row" {
                        input name="pick_q" value=(pick_q) placeholder="filter ids" aria-label="Filter id choices";
                    }
                }
                @for field in fields {
                    div class="row" {
                        label {
                            (field.name)
                            @if field.required { " *" }
                            " "
                            @if field.options.is_empty() {
                                (param_input(field))
                            } @else {
                                select name=(field.name) required[field.required] aria-label=(field.name) {
                                    option value="" { "pick " (field.name) }
                                    @for id in &field.options {
                                        option value=(id) selected[*id == field.value] { (id) }
                                    }
                                }
                            }
                        }
                        span class="doc" { " " code { (field.label) } }
                        @if !field.doc.is_empty() { span class="doc" { " — " (field.doc) } }
                    }
                }
                button { "Run" }
            }
            @if let Some((status, body)) = result {
                div class=(if status.ok { "out" } else { "out bad" }) {
                    div { "GET " (status.url) " → " (status.code) }
                    (json_details("result", body))
                    (value_table(body))
                }
            }
        },
    )
}

pub struct StatusLine {
    pub url: String,
    pub code: u16,
    pub ok: bool,
}

pub fn projections_page(rows: &[Value]) -> Markup {
    page(
        "Projections",
        "projections",
        &[("Projections", None)],
        html! {
            h2 { "Projections" }
            p class="doc" { "Position, lag, the runner that holds the projection, events set aside, and leftover versions." }
            @if rows.is_empty() {
                p class="doc" { "No projection has stored a checkpoint yet." }
            } @else {
                table {
                    thead { tr {
                        th { "name" } th { "version" } th { "active" } th { "position" }
                        th { "lag" } th { "holder" } th { "stale versions" } th { "set aside" }
                    } }
                    tbody {
                        @for row in rows {
                            tr {
                                td {
                                    @if let Some(name) = row.get("name").and_then(Value::as_str) {
                                        a href=(format!("/_triad/x/projections/{}", enc(name))) { code { (name) } }
                                    }
                                }
                                td { (json_text(row, "version")) }
                                td { @if row.get("active").and_then(Value::as_bool) == Some(true) { "yes" } }
                                td { (json_text(row, "position")) }
                                td { (json_text(row, "lag")) }
                                td { (json_text(row, "holder")) }
                                td { (json_text(row, "stale_versions")) }
                                td { (json_details("set aside", row.get("set_aside").unwrap_or(&Value::Null))) }
                            }
                        }
                    }
                }
            }
        },
    )
}

pub fn projection_rows_page(
    name: &str,
    version: u32,
    search: &str,
    aggregate: Option<&str>,
    rows: &[(String, Value)],
    more: bool,
) -> Markup {
    let next = rows.last().map(|(key, _)| {
        format!(
            "/_triad/x/projections/{}?q={}&after={}",
            enc(name),
            enc(search),
            enc(key)
        )
    });
    page(
        name,
        "projections",
        &[("Projections", Some("/_triad/x/projections")), (name, None)],
        html! {
            h2 { (name) }
            p class="doc" { "Version " (version) ". Row keys link to the stream when the projection reads one aggregate." }
            form class="row" method="get" data-on:change="el.requestSubmit()" {
                input name="q" value=(search) placeholder="search keys" aria-label="Search rows";
                button { "Search" }
            }
            @if rows.is_empty() {
                p class="doc" { "No rows." }
            } @else {
                table {
                    thead { tr { th { "key" } th { "row" } } }
                    tbody {
                        @for (key, doc) in rows {
                            tr {
                                td {
                                    @if let Some(aggregate) = aggregate {
                                        a href=(stream_href(aggregate, key)) { (key) }
                                    } @else {
                                        (key)
                                    }
                                }
                                td { (json_details("row", doc)) }
                            }
                        }
                    }
                }
                @if more {
                    @if let Some(next) = next { p { a href=(next) { "Next page" } } }
                }
            }
        },
    )
}

pub struct LogView<'a> {
    pub title: &'a str,
    pub active: &'a str,
    pub action: &'a str,
    pub feed: bool,
    pub head: u64,
    pub lag: u64,
    pub waiting: Option<(u64, u64)>,
    pub event_types: &'a [String],
    pub aggregates: &'a [String],
    pub streams: &'a [String],
    pub actors: &'a [String],
    pub tenants: &'a [String],
    pub processes: &'a [String],
    pub selected_type: &'a str,
    pub selected_aggregate: &'a str,
    pub selected_stream: &'a str,
    pub selected_actor: &'a str,
    pub selected_tenant: &'a str,
    pub selected_process: &'a str,
    pub search: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub histogram: &'a [LogBucket],
    pub truncated_chart: bool,
    pub records: &'a [LogRecord],
    pub more_href: Option<String>,
    pub tail: bool,
    pub tail_href: String,
    pub preserved: String,
}

pub fn log_page(view: &LogView<'_>) -> Markup {
    page(
        view.title,
        view.active,
        &[(view.title, None)],
        html! {
            h2 { (view.title) }
            p class="doc" {
                "Head " (view.head) " · projection lag " (view.lag)
                @if let Some((position, waited_ms)) = view.waiting {
                    " · waiting at position " (position) " for " (waited_ms / 1000) "s"
                }
            }
            @if view.feed {
                div class="row" {
                    a class="chip" href=(with_param(view.action, &view.preserved, "type", "")) { "every type" }
                    @for kind in view.event_types {
                        a class=(if *kind == view.selected_type { "chip on" } else { "chip" })
                            href=(with_param(view.action, &view.preserved, "type", kind)) { (kind) }
                    }
                }
            }
            form method="get" action=(view.action) data-on:change="el.requestSubmit()" {
                div class="row" {
                    (select_filter("type", "event type", view.event_types, view.selected_type, true))
                    (select_filter("aggregate", "aggregate", view.aggregates, view.selected_aggregate, false))
                    (select_filter("stream", "stream", view.streams, view.selected_stream, false))
                    (select_filter("actor", "actor", view.actors, view.selected_actor, false))
                    (select_filter("tenant", "tenant", view.tenants, view.selected_tenant, false))
                    (select_filter("process", "process", view.processes, view.selected_process, false))
                }
                div class="row" {
                    input name="q" value=(view.search) placeholder="search" aria-label="Search";
                    input name="from" value=(view.from) placeholder="from" aria-label="From";
                    input name="to" value=(view.to) placeholder="to" aria-label="To";
                    button { "Filter" }
                    @if view.tail {
                        a href=(view.action.to_string() + &view.preserved) { "Stop tail" }
                    } @else {
                        a href=(&view.tail_href) { "Live tail" }
                    }
                }
            }
            @if view.truncated_chart {
                p class="doc" { "The chart counts the first 20,000 matching events." }
            }
            @if view.histogram.is_empty() {
                p class="doc" { "No events in this selection." }
            } @else {
                (histogram(view.action, &view.preserved, view.histogram))
            }
            table {
                thead { tr {
                    th { "#" } th { "trace" } th { "when" } th { "stream" } th { "event" }
                    th { "payload" } th { "metadata" }
                } }
                @if view.tail {
                    tbody id="log-rows" data-on:load=(format!("@get('{}')", view.tail_href)) {
                        (log_rows(view.records))
                    }
                } @else {
                    tbody id="log-rows" { (log_rows(view.records)) }
                }
            }
            @if let Some(more) = &view.more_href {
                p { a href=(more) { "Next page" } }
            }
        },
    )
}

pub fn log_rows(records: &[LogRecord]) -> Markup {
    html! {
        @for record in records {
            tr {
                td { (record.position) }
                td { a href=(format!("/_triad/x/trace/{}", record.position)) { "trace" } }
                td { (format_ms(record.recorded_at_ms)) }
                td {
                    a href=(stream_href(&record.aggregate, &record.stream_id)) {
                        code { (record.aggregate) "/" (record.stream_id) }
                    }
                    " "
                    small { "v" (record.stream_version) }
                }
                td {
                    a href=(format!("/_triad/x/event/{}", enc(&record.event_id))) { code { (record.event_type) } }
                    @if record.schema_version > 1 { small { " schema " (record.schema_version) } }
                }
                td { (json_details("payload", &record.payload)) }
                td { (meta_cell(record)) }
            }
        }
    }
}

pub fn event_page(record: &LogRecord, caused: &[LogRecord], note: &Value) -> Markup {
    page(
        &record.event_id,
        "events",
        &[
            ("Events", Some("/_triad/x/events")),
            (&record.event_type, None),
        ],
        html! {
            h2 { (record.event_type) }
            p class="doc" { "Position " (record.position) " · " (format_ms(record.recorded_at_ms)) }
            (links_for(record))
            (json_details("payload", &record.payload))
            (json_details("metadata", &meta_value(record)))
            (json_details("flow", note))
            h3 { "Caused by this event" }
            @if caused.is_empty() {
                p class="doc" { "Nothing in the log names this event as its cause." }
            } @else {
                (event_table(caused))
            }
        },
    )
}

pub fn trace_page(body: &Value) -> Markup {
    let events = body.get("events").and_then(Value::as_array);
    let position = body.get("position").and_then(Value::as_u64).unwrap_or(0);
    page(
        "Trace",
        "trace",
        &[
            ("Trace", Some("/_triad/x/trace")),
            (&position.to_string(), None),
        ],
        html! {
            h2 { "Trace #" (position) }
            p class="doc" {
                "Root #" (body.get("root").and_then(Value::as_u64).unwrap_or(0))
                @if body.get("complete").and_then(Value::as_bool) == Some(false) {
                    " (its cause is not in the store)"
                }
                @if let Some(from) = body.get("from").and_then(Value::as_u64).filter(|from| *from > 0) {
                    " · from event " (from + 1) " of the walk"
                }
            }
            ol class="tree" {
                @for event in events.into_iter().flatten() {
                    li class=(if event.get("focus").and_then(Value::as_bool) == Some(true) { "focus" } else { "" })
                        style=(format!("margin-left:{}rem", event.get("depth").and_then(Value::as_u64).unwrap_or(0) as f32 * 1.25)) {
                        (trace_event(event))
                    }
                }
            }
            @if let Some(next) = body.get("next").and_then(Value::as_u64) {
                p { a href=(format!("/_triad/x/trace/{position}?from={next}")) { "Next events of this trace" } }
            }
        },
    )
}

pub fn trace_home(records: &[LogRecord]) -> Markup {
    page(
        "Trace",
        "trace",
        &[("Trace", None)],
        html! {
            h2 { "Trace" }
            p class="doc" { "Pick an event. The trace walks causation up to the originating event and down to what followed." }
            (event_table(records))
        },
    )
}

pub fn correlation_page(id: &str, records: &[LogRecord], next: Option<&str>) -> Markup {
    page(
        "Correlation",
        "events",
        &[("Correlation", None), (id, None)],
        html! {
            h2 { "Correlation " (id) }
            p class="doc" { "Every event stored with this correlation id, looked up in the store." }
            (event_table(records))
            @if let Some(next) = next {
                p { a href=(next) { "Next page" } }
            }
        },
    )
}

pub fn find_page(query: &str, hits: &[(String, String)]) -> Markup {
    page(
        "Find",
        "streams",
        &[("Find", None)],
        html! {
            h2 { "Find" }
            p class="doc" { "Nothing matched " code { (query) } " exactly. These streams contain it." }
            ul {
                @for (label, href) in hits {
                    li { a href=(href) { (label) } }
                }
            }
        },
    )
}

pub fn try_page(
    aggregate: &str,
    command: &str,
    ids: &[String],
    selected: &str,
    route: &str,
) -> Markup {
    let href = if selected.is_empty() {
        format!("/_triad#try={aggregate}/{command}")
    } else {
        format!("/_triad#try={aggregate}/{command}/{selected}")
    };
    page(
        command,
        "model",
        &[
            ("Model", Some("/_triad#model")),
            (aggregate, None),
            (command, None),
        ],
        html! {
            h2 { (aggregate) "." (command) }
            p class="doc" {
                "Pick a stream. Send posts to "
                code { (route) }
                ", so authorize still runs."
            }
            form class="row" method="get" data-on:change="el.requestSubmit()" {
                select name="id" aria-label="Stream" {
                    option value="" { "pick a stream" }
                    @for id in ids {
                        option value=(id) selected[*id == selected] { (id) }
                    }
                }
                button { "Use" }
            }
            p { a class="go" href=(href) { "Send in the model tab" } }
        },
    )
}

pub fn missing(what: &str) -> Markup {
    page(
        "Not found",
        "",
        &[],
        html! {
            h2 { "Not found" }
            p { (what) }
        },
    )
}

pub fn problem_page(status: u16, detail: &str) -> Markup {
    page(
        "Error",
        "",
        &[],
        html! {
            h2 { "Store unavailable" }
            p class="out bad" { (status) " " (detail) }
        },
    )
}

fn event_table(records: &[LogRecord]) -> Markup {
    html! {
        table {
            thead { tr {
                th { "#" } th { "trace" } th { "when" } th { "stream" }
                th { "event" } th { "payload" } th { "metadata" }
            } }
            tbody { (log_rows(records)) }
        }
    }
}

fn trace_event(event: &Value) -> Markup {
    let position = event.get("position").and_then(Value::as_u64).unwrap_or(0);
    let aggregate = event.get("aggregate").and_then(Value::as_str).unwrap_or("");
    let stream = event.get("stream_id").and_then(Value::as_str).unwrap_or("");
    let kind = event
        .get("event_type")
        .and_then(Value::as_str)
        .unwrap_or("");
    let event_id = event.get("event_id").and_then(Value::as_str).unwrap_or("");
    html! {
        div {
            a href=(format!("/_triad/x/trace/{position}")) { "#" (position) }
            " "
            a href=(stream_href(aggregate, stream)) { code { (aggregate) "/" (stream) } }
            " "
            a href=(format!("/_triad/x/event/{}", enc(event_id))) { code { (kind) } }
        }
        div class="doc" {
            @if let Some(process) = event.get("process").and_then(Value::as_str) {
                "sent by process " code { (process) } " · "
            }
            @if let Some(commands) = event.get("commands").and_then(Value::as_array) {
                "command "
                @for command in commands {
                    @if let Some(name) = command.as_str() {
                        @let href = command_href(name, stream);
                        a href=(href) { code { (name) } }
                        " "
                    }
                }
            }
        }
        div class="doc" {
            @if let Some(projections) = event.get("projections").and_then(Value::as_array) {
                @for projection in projections {
                    @if let Some(name) = projection.get("name").and_then(Value::as_str) {
                        a href=(format!("/_triad/x/projections/{}", enc(name))) { (name) }
                        " "
                    }
                }
            }
            @if let Some(queries) = event.get("queries").and_then(Value::as_array) {
                "→ "
                @for query in queries {
                    @if let Some(name) = query.get("name").and_then(Value::as_str) {
                        a href=(format!("/_triad/x/queries/{}", enc(name))) { (name) }
                        @if query.get("live").and_then(Value::as_bool) == Some(true) {
                            " "
                            @if let Some(route) = query.get("route").and_then(Value::as_str) {
                                a href=(live_href(route, stream)) { "live" }
                            }
                        }
                        " "
                    }
                }
            }
        }
        (links_for_value(event))
    }
}

fn links_for(record: &LogRecord) -> Markup {
    html! {
        p class="row" {
            a href=(stream_href(&record.aggregate, &record.stream_id)) { "stream" }
            a href=(format!("/_triad/x/trace/{}", record.position)) { "trace" }
            @if let Some(id) = &record.meta.correlation_id {
                a href=(format!("/_triad/x/correlation/{}", enc(id))) { "correlation" }
            }
            @if let Some(id) = &record.meta.causation_id {
                a href=(format!("/_triad/x/event/{}", enc(id))) { "cause" }
            }
            a href=(format!("/_triad/x/caused/{}", enc(&record.event_id))) { "effects" }
        }
    }
}

fn links_for_value(event: &Value) -> Markup {
    html! {
        p class="row" {
            @if let Some(id) = event.pointer("/meta/correlation_id").and_then(Value::as_str) {
                a href=(format!("/_triad/x/correlation/{}", enc(id))) { "correlation" }
            }
            @if let Some(id) = event.pointer("/meta/causation_id").and_then(Value::as_str) {
                a href=(format!("/_triad/x/event/{}", enc(id))) { "cause" }
            }
            @if let Some(id) = event.get("event_id").and_then(Value::as_str) {
                a href=(format!("/_triad/x/caused/{}", enc(id))) { "effects" }
            }
        }
    }
}

fn meta_cell(record: &LogRecord) -> Markup {
    html! {
        details {
            summary { "metadata" }
            ul {
                li { "event " a href=(format!("/_triad/x/event/{}", enc(&record.event_id))) { code { (record.event_id) } } }
                li { "actor " (record.meta.actor.as_deref().unwrap_or("—")) }
                li { "tenant " (record.meta.tenant.as_deref().unwrap_or("—")) }
                li {
                    "correlation "
                    @if let Some(id) = &record.meta.correlation_id {
                        a href=(format!("/_triad/x/correlation/{}", enc(id))) { code { (id) } }
                    } @else { "—" }
                }
                li {
                    "causation "
                    @if let Some(id) = &record.meta.causation_id {
                        a href=(format!("/_triad/x/event/{}", enc(id))) { code { (id) } }
                    } @else { "—" }
                }
                li { "schema " (record.schema_version) }
                li { "recorded " (format_ms(record.recorded_at_ms)) " (" (record.recorded_at_ms) ")" }
            }
        }
    }
}

fn meta_value(record: &LogRecord) -> Value {
    serde_json::json!({
        "event_id": record.event_id,
        "actor": record.meta.actor,
        "tenant": record.meta.tenant,
        "correlation_id": record.meta.correlation_id,
        "causation_id": record.meta.causation_id,
        "schema_version": record.schema_version,
        "recorded_at_ms": record.recorded_at_ms,
        "position": record.position,
        "stream_version": record.stream_version,
    })
}

fn histogram(action: &str, preserved: &str, buckets: &[LogBucket]) -> Markup {
    let max = buckets
        .iter()
        .map(|bucket| bucket.count)
        .max()
        .unwrap_or(1)
        .max(1);
    let solo = buckets.len() == 1;
    html! {
        div class="hist" {
            @for bucket in buckets {
                @if bucket.count == 0 {
                    span {}
                } @else {
                    @let height = (bucket.count.saturating_mul(100) / max).max(2);
                    a.solo[solo]
                        style=(format!("height:{height}%"))
                        title=(format!("{} events", bucket.count))
                        href=(with_range(action, preserved, bucket.start_ms, bucket.end_ms)) {}
                }
            }
        }
    }
}

fn select_filter(
    name: &str,
    label: &str,
    options: &[String],
    selected: &str,
    blank_all: bool,
) -> Markup {
    html! {
        select name=(name) aria-label=(label) {
            option value="" selected[selected.is_empty()] {
                @if blank_all { "every " (label) } @else { (label) }
            }
            @for option in options {
                option value=(option) selected[*option == selected] { (option) }
            }
        }
    }
}

fn json_details(summary: &str, value: &Value) -> Markup {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    html! {
        details {
            summary { (summary) }
            pre { (text) }
        }
    }
}

fn value_table(value: &Value) -> Markup {
    let rows: Vec<&Value> = match value {
        Value::Array(rows) => rows.iter().filter(|row| row.is_object()).collect(),
        Value::Object(_) => vec![value],
        _ => Vec::new(),
    };
    if rows.is_empty() {
        return html! {};
    }
    let mut columns = Vec::new();
    for row in &rows {
        if let Value::Object(map) = row {
            for key in map.keys() {
                if !columns.iter().any(|have: &String| have == key) {
                    columns.push(key.clone());
                }
            }
        }
    }
    html! {
        table {
            thead { tr { @for column in &columns { th { (column) } } } }
            tbody {
                @for row in rows {
                    tr {
                        @for column in &columns {
                            td { (cell(row.get(column))) }
                        }
                    }
                }
            }
        }
    }
}

fn cell(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "—".into(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn json_text(value: &Value, key: &str) -> String {
    match value.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn live_href(route: &str, stream: &str) -> String {
    let mut path = route.to_owned();
    if let Some(start) = path.find('{') {
        if let Some(end) = path[start..].find('}') {
            path.replace_range(start..=start + end, &enc(stream));
        }
    }
    format!("{path}/live")
}

fn command_href(name: &str, stream: &str) -> String {
    match name.split_once('.') {
        Some((aggregate, command)) => format!(
            "/_triad/x/try/{}/{}?id={}",
            enc(aggregate),
            enc(command),
            enc(stream)
        ),
        None => "/_triad#model".into(),
    }
}

pub fn stream_href(aggregate: &str, id: &str) -> String {
    format!("/_triad/x/streams/{}/{}", enc(aggregate), enc(id))
}

fn persistence_name(persistence: triad_core::Persistence) -> &'static str {
    match persistence {
        triad_core::Persistence::EventSourced => "event sourced",
        triad_core::Persistence::StateStored => "state stored",
    }
}

pub fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn format_ms(ms: i64) -> String {
    if ms <= 0 {
        return "—".into();
    }
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400) as u64;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

/// Replaces or adds one query parameter, keeping the others in `preserved` (`&a=1&b=2`).
pub fn with_param(action: &str, preserved: &str, key: &str, value: &str) -> String {
    let mut parts: Vec<(String, String)> = preserved
        .trim_start_matches('?')
        .split('&')
        .filter(|part| !part.is_empty())
        .filter_map(|part| {
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            if k == key || k == "after" || k == "tail" {
                None
            } else {
                Some((k.to_owned(), v.to_owned()))
            }
        })
        .collect();
    if !value.is_empty() {
        parts.push((key.to_owned(), enc(value)));
    }
    let query: Vec<String> = parts.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    if query.is_empty() {
        action.to_owned()
    } else {
        format!("{action}?{}", query.join("&"))
    }
}

fn with_range(action: &str, preserved: &str, from: i64, to: i64) -> String {
    let without = with_param(action, preserved, "from", &from.to_string());
    let preserved = without
        .split_once('?')
        .map(|(_, query)| format!("?{query}"))
        .unwrap_or_default();
    with_param(action, &preserved, "to", &to.to_string())
}

pub fn preserved(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (key, value) in pairs {
        if value.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('&');
        } else {
            out.push('?');
        }
        out.push_str(key);
        out.push('=');
        out.push_str(&enc(value));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_page_names_an_open_hole() {
        let html = stream_detail(&StreamDetail {
            aggregate: "Account",
            id: "a1",
            persistence: "event sourced",
            state: None,
            version: 2,
            events: &[],
            event_types: &[],
            selected_type: "",
            from: "",
            to: "",
            more_href: None,
            waiting: Some((12, 2_500)),
            travel: None,
        })
        .into_string();
        assert!(html.contains("waiting at position 12 for 2s"), "{html}");
        assert!(html.contains("?at=2"), "a link into time travel: {html}");
    }

    #[test]
    fn a_typed_parameter_gets_a_matching_input_and_label() {
        use serde_json::json;
        assert_eq!(
            ParamKind::of(&json!({"type": "integer"})),
            ParamKind::Integer
        );
        assert_eq!(
            ParamKind::of(&json!({"type": ["number", "null"]})),
            ParamKind::Number
        );
        assert_eq!(
            ParamKind::of(&json!({"type": "boolean"})),
            ParamKind::Boolean
        );
        assert_eq!(
            ParamKind::of(&json!({"oneOf": [{"const": "open"}, {"const": "closed"}]})),
            ParamKind::Choice(vec!["open".into(), "closed".into()])
        );
        assert_eq!(ParamKind::of(&Value::Null), ParamKind::Text);
        let param = |schema: Value| triad_core::query::QueryParamModel {
            name: "page".into(),
            doc: String::new(),
            required: false,
            schema,
            id_of: None,
        };
        assert_eq!(
            param_label(&param(json!({"type": "integer", "format": "uint32"}))),
            "integer (uint32)"
        );
        assert_eq!(param_label(&param(Value::Null)), "text");
        let field = ParamField {
            name: "page".into(),
            doc: String::new(),
            required: false,
            value: "2".into(),
            options: Vec::new(),
            kind: ParamKind::Integer,
            label: "integer".into(),
        };
        let html = param_input(&field).into_string();
        assert!(html.contains("type=\"number\""), "{html}");
        assert!(html.contains("value=\"2\""), "{html}");
    }

    #[test]
    fn a_stream_page_at_a_version_shows_that_state_and_steps() {
        let state = serde_json::json!({ "balance": 10 });
        let html = stream_detail(&StreamDetail {
            aggregate: "Account",
            id: "a1",
            persistence: "event sourced",
            state: None,
            version: 3,
            events: &[],
            event_types: &[],
            selected_type: "",
            from: "",
            to: "",
            more_href: None,
            waiting: None,
            travel: Some(Travel {
                at: 2,
                state: Ok(&state),
                event_type: Some("Deposited"),
            }),
        })
        .into_string();
        assert!(html.contains("State at version 2 of 3"), "{html}");
        assert!(html.contains("&quot;balance&quot;: 10"), "{html}");
        assert!(html.contains("?at=1") && html.contains("?at=3"), "{html}");
        assert!(html.contains("Deposited"), "{html}");
    }
}
