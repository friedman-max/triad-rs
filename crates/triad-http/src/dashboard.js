"use strict";
// The triad explorer at /_triad. One page, routed by the hash so every view has a link you can
// share: #streams/Account, #stream/Account/acc-1, #event/121, #log?actor=bob, #trace/121.
// No framework and no inline script: a web app's `script-src 'self'` policy allows this file.

const $ = (id) => document.getElementById(id);
const el = (tag, attrs = {}, ...children) => {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === "class") node.className = v;
    else if (k === "style" && typeof v === "object") Object.assign(node.style, v);
    else if (k.startsWith("on") && typeof v === "function") node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v === true ? "" : String(v));
  }
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false || child === "") continue;
    node.append(child instanceof Node ? child : String(child));
  }
  return node;
};
// replaceChildren with nested arrays flattened and empty values dropped, as el does.
const put = (node, ...children) => {
  node.replaceChildren(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false && c !== "")
    .map((c) => c instanceof Node ? c : String(c)));
  return node;
};
const svg = (markup) => { const t = document.createElement("template"); t.innerHTML = markup.trim(); return t.content.firstChild; };
const CHEVRON = '<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><path d="M4.5 2.5 8 6l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const CROSS = '<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="m2 2 6 6M8 2 2 8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>';
const SEARCH = '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.6" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="m10.5 10.5 3 3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>';
const pretty = (value) => JSON.stringify(value, null, 2);
const variant = (value) => value && typeof value === "object" ? Object.keys(value)[0] : String(value);
const plural = (n, one, many = one + "s") => `${n} ${n === 1 ? one : many}`;
const enc = encodeURIComponent;

// ---------------------------------------------------------------------------------------------
// What the page knows: the model, how commands arrive, and a short-lived index of streams.

const S = { model: null, routes: {}, forms: {}, head: 0, streams: null, streamsAt: 0, runs: {} };

async function getJson(url, options) {
  const started = performance.now();
  let response;
  try { response = await fetch(url, options); } catch (error) {
    return { ok: false, status: 0, body: { title: "network error", detail: String(error) }, ms: 0 };
  }
  const text = await response.text();
  let body; try { body = JSON.parse(text); } catch { body = text; }
  return { ok: response.ok, status: response.status, body, ms: Math.round(performance.now() - started) };
}

// Every stream in the store, by aggregate. Read from the global log by the server; cached briefly
// so the find box, the id pickers and the stream list share one read.
async function streamIndex(force = false) {
  if (!force && S.streams && performance.now() - S.streamsAt < 3000) return S.streams;
  const result = await getJson("/_triad/streams");
  S.streams = result;
  S.streamsAt = performance.now();
  if (result.ok) S.head = Math.max(S.head, result.body.head || 0);
  return result;
}
const streamsOf = (index, aggregate) => {
  if (!index || !index.ok) return [];
  const found = index.body.aggregates.find((a) => a.name === aggregate);
  return found ? found.streams : [];
};
// Which aggregate owns a stream id, when exactly one does.
function ownerOf(index, id) {
  if (!index || !index.ok) return null;
  const owners = index.body.aggregates.filter((a) => a.streams.some((s) => s.id === id));
  return owners.length === 1 ? owners[0].name : null;
}

// ---------------------------------------------------------------------------------------------
// Time. A log record carries `recorded_at_ms`; without it, event ids are UUIDv7, whose first
// 48 bits are the milliseconds it was written.

function idTime(id) {
  if (typeof id !== "string") return null;
  const hex = id.replace(/-/g, "");
  if (hex.length !== 32 || hex[12] !== "7") return null;
  const ms = parseInt(hex.slice(0, 12), 16);
  return Number.isFinite(ms) ? ms : null;
}
const timeOf = (r) => r && r.recorded_at_ms ? r.recorded_at_ms : idTime(r && r.event_id);
const clock = (ms) => ms == null ? "—" : new Date(ms).toISOString().slice(11, 23);
const minute = (ms) => new Date(ms).toISOString().slice(11, 16);
const stamp = (ms) => ms == null ? "—" : new Date(ms).toISOString().replace("T", " ").slice(0, 23) + "Z";
function ago(ms) {
  if (ms == null) return "";
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 45) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} d ago`;
}
// "2026-12-05 18:50" (read as UTC, as the page shows times) to milliseconds.
function parseWhen(text) {
  const t = text.trim();
  if (!t || t === "now") return null;
  const ms = Date.parse(t.replace(" ", "T") + (/[zZ]|[+-]\d\d:?\d\d$/.test(t) ? "" : "Z"));
  return Number.isFinite(ms) ? ms : null;
}

// ---------------------------------------------------------------------------------------------
// JSON, drawn line by line: keys blue, strings green, numbers bold.

function jsonView(value) {
  const box = el("div", { class: "json" });
  const walk = (key, x, depth, last) => {
    const pad = depth * 16 + "px";
    const line = el("div", { style: { paddingLeft: pad } });
    if (key !== null) line.append(el("span", { class: "k" }, JSON.stringify(key)), el("span", { class: "p" }, ": "));
    const comma = last ? "" : ",";
    if (x && typeof x === "object") {
      const open = Array.isArray(x) ? "[" : "{", close = Array.isArray(x) ? "]" : "}";
      const keys = Object.keys(x);
      if (!keys.length) { line.append(el("span", { class: "p" }, open + close + comma)); box.append(line); return; }
      line.append(el("span", { class: "p" }, open)); box.append(line);
      keys.forEach((k, i) => walk(Array.isArray(x) ? null : k, x[k], depth + 1, i === keys.length - 1));
      box.append(el("div", { style: { paddingLeft: pad } }, el("span", { class: "p" }, close + comma)));
      return;
    }
    line.append(el("span", { class: typeof x === "string" ? "s" : "n" }, JSON.stringify(x)), el("span", { class: "p" }, comma));
    box.append(line);
  };
  walk(null, value, 0, true);
  return box;
}
// One line: the fields inside the event's variant.
function preview(payload) {
  const inner = payload && typeof payload === "object" ? Object.values(payload)[0] : payload;
  if (inner && typeof inner === "object") {
    const entries = Object.entries(inner);
    return entries.length ? entries.map(([k, v]) => `${k}: ${JSON.stringify(v)}`).join("   ") : "{}";
  }
  return inner === undefined ? "" : JSON.stringify(inner);
}
const copy = (text) => navigator.clipboard && navigator.clipboard.writeText(text).catch(() => {});
const copyButton = (label, text, cls = "btn") => el("button", { type: "button", class: cls,
  onclick: (e) => { copy(typeof text === "function" ? text() : text); const b = e.currentTarget; const was = b.textContent; b.textContent = "Copied"; setTimeout(() => { b.textContent = was; }, 1200); } }, label);

// A grid table: --cols sets the columns, --minw the width below which it scrolls.
const table = (label, cols, minw, head, rows) => el("div", { class: "scroll" },
  el("div", { class: "gt", role: "table", "aria-label": label, style: `--cols: ${cols}; --minw: ${minw}` },
    el("div", { class: "gh", role: "row" }, head.map((h) => typeof h === "string" ? el("span", { role: "columnheader" }, h) : h)),
    rows));
const cell = (cls, ...children) => el("span", { role: "cell", class: cls }, ...children);
const link = (href, cls, ...children) => el("a", { href, class: cls }, ...children);

// Hrefs, in one place.
const H = {
  stream: (aggregate, id) => `#stream/${enc(aggregate)}/${enc(id)}`,
  streams: (aggregate) => aggregate ? `#streams/${enc(aggregate)}` : "#streams",
  event: (position) => `#event/${position}`,
  trace: (position) => `#trace/${position}`,
  log: (params) => "#log" + (params ? "?" + new URLSearchParams(params) : ""),
  projection: (name) => `#projections/${enc(name)}`,
  query: (name) => `#queries/${enc(name)}`,
  model: (name, kind) => kind ? `#model/${kind}/${enc(name)}` : `#model/${enc(name)}`,
};
const streamName = (r) => `${r.aggregate}/${r.stream_id}`;
const processOf = (meta) => meta && meta.actor && meta.actor.startsWith("process:") ? meta.actor.slice(8) : null;

// ---------------------------------------------------------------------------------------------
// The shell: tabs, breadcrumbs with the API url this view reads, and the find box.

function setTab(tab) {
  for (const a of document.querySelectorAll(".xtabs .xtab")) {
    if (a.dataset.tab === tab) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current");
  }
}
function guideHref() {
  const tab = document.querySelector("[data-tab=guide]");
  return tab ? tab.getAttribute("href") : "/_triad/x/guide";
}
// begin:walkthrough-target
// `#guide` and `#tour`, and a bare `/_triad`, are the one walkthrough. Anything else stays.
function walkthroughTarget(hash, guideHref) {
  const name = String(hash || "").replace(/^#/, "").split(/[/?]/)[0];
  if (name !== "" && name !== "guide" && name !== "tour") return null;
  const base = String(guideHref || "/_triad/x/guide").split("#")[0];
  return base + "#" + (name === "tour" ? "tour" : "guide");
}
// end:walkthrough-target
function redirectWalkthrough() {
  const target = walkthroughTarget(location.hash, guideHref());
  if (!target) return false;
  location.replace(target);
  return true;
}
function crumbs(items, url) {
  const nav = $("crumbs");
  const parts = [link(guideHref(), "lk", "Explorer")];
  items.forEach(([label, href, mono], i) => {
    parts.push(el("span", { class: "sep", "aria-hidden": "true" }, "/"));
    if (i === items.length - 1) parts.push(el("span", { class: "cur" + (mono ? " mono" : ""), "aria-current": "page" }, label));
    else parts.push(link(href, "lk" + (mono ? " mono" : ""), label));
  });
  put(nav, parts, url ? el("span", { class: "url", id: "crumb-url" }, url) : el("span", { class: "url" }),
    copyButton("Copy link", () => location.href, "btn sm"));
}
const setCrumbUrl = (url) => { const node = $("crumb-url"); if (node) node.textContent = url; };

const storeDown = (result, retry) => el("div", {},
  el("div", { class: "status down", style: "margin-bottom:12px" }, el("span", { class: "er b" }, "store unreachable"),
    el("span", {}, (result.body && (result.body.detail || result.body.title)) || `HTTP ${result.status}`)),
  el("div", { class: "box emp" }, el("span", {}, "The dashboard can't reach the event store, so nothing here is current."),
    el("button", { type: "button", class: "btn pri", onclick: retry }, "Retry now"),
    el("span", { class: "mono q" }, "start the database, then retry")));
const problemBox = (result) => el("div", { class: "box emp" },
  el("span", { class: "er b" }, (result.body && result.body.title) || `HTTP ${result.status}`),
  el("span", {}, (result.body && result.body.detail) || (typeof result.body === "string" ? result.body : "")));
const noEvents = () => el("div", { class: "box emp" }, el("span", {}, "No events have been recorded in this database yet."),
  el("a", { class: "btn pri", href: "#model" }, "Send a first command from the Model tab"));

// How commands reach an aggregate: a JSON route (triad-http), forms (a triad-web feature), or
// neither, when only processes and server code send them.
function via(name) {
  if (S.routes[name]) return { short: "JSON · " + S.routes[name], long: `Commands arrive as JSON: POST ${S.routes[name]}/{id}/commands.` };
  if (S.forms[name]) return { short: "forms · " + S.forms[name], long: `Commands arrive from this app's HTML forms: POST ${S.forms[name]}/{id}/commands/{Command}.` };
  return { short: "processes only", long: "No HTTP route sends its commands: processes or server code do." };
}
const modeLabel = (persistence) => persistence === "state_stored" ? "state stored" : "event sourced";

// ---------------------------------------------------------------------------------------------
// Router. Each view renders into #view; a later navigation cancels an earlier one's renders and
// stops its timers.

let token = 0;
let cleanups = [];
const onLeave = (fn) => cleanups.push(fn);
const view = () => $("view");

function parseHash() {
  const raw = location.hash.slice(1);
  const legacy = /^trace=(\d+)$/.exec(raw);
  if (legacy) return { parts: ["trace", legacy[1]], params: new URLSearchParams() };
  // `#try=Agg/Cmd[/id]`, linked from the server-rendered explorer: open the command composer.
  const tried = /^try=([^/]+)\/([^/]+)(?:\/(.*))?$/.exec(raw);
  if (tried) {
    const params = new URLSearchParams({ try: decodeURIComponent(tried[2]) });
    if (tried[3]) params.set("id", decodeURIComponent(tried[3]));
    return { parts: ["model", decodeURIComponent(tried[1])], params };
  }
  const [path, query] = raw.split("?");
  return { parts: path.split("/").filter(Boolean).map(decodeURIComponent), params: new URLSearchParams(query || "") };
}
// Change the hash's query without re-rendering (filters, picked ids).
function replaceParams(params) {
  const { parts } = parseHash();
  const query = params.toString();
  history.replaceState(null, "", "#" + parts.map(enc).join("/") + (query ? "?" + query : ""));
}

async function route() {
  if (redirectWalkthrough()) return;
  for (const fn of cleanups) fn();
  cleanups = [];
  const mine = ++token;
  const live = () => mine === token;
  const { parts, params } = parseHash();
  const [name = "guide", ...rest] = parts;
  window.scrollTo(0, 0);
  const views = { guide: guideView, model: modelView, queries: queriesView, projections: projectionsView,
    streams: streamsView, stream: streamView, event: eventView, events: (r, p, l) => eventsView("events", p, l),
    log: (r, p, l) => eventsView("log", p, l), trace: traceView, components: frameView("components") };
  const render = views[name] || guideView;
  try { await render(rest, params, live); } catch (error) {
    if (live()) put(view(), el("div", { class: "box emp" }, el("span", { class: "er b" }, "This view failed"), el("span", { class: "mono" }, String(error))));
    console.error(error);
  }
}
window.addEventListener("hashchange", route);

$("find").addEventListener("submit", async (e) => {
  e.preventDefault();
  const text = $("find-input").value.trim();
  if (!text) return;
  const position = /^#?(\d+)$/.exec(text);
  if (position) { location.hash = H.event(position[1]); return; }
  const index = await streamIndex();
  const owner = ownerOf(index, text);
  if (owner) { location.hash = H.stream(owner, text); return; }
  location.hash = H.log({ q: text });
});

// ---------------------------------------------------------------------------------------------
// Guide: the flow from request to live page, and where each step is in this app.

async function guideView(rest, params, live) {
  setTab("guide");
  crumbs([["Guide"]], "/_triad/flow.svg");
  const [picture, flow, log] = await Promise.all([fetch("/_triad/flow.svg").then((r) => r.text()), getJson("/_triad/flow.json"), getJson("/_triad/log?limit=1")]);
  if (!live()) return;
  if (log.ok) S.head = log.body.head;
  const stages = flow.ok ? flow.body : [];
  const box = el("div", { class: "flow-wrap" });
  box.innerHTML = picture; // the server's own diagram, no script
  const steps = el("ol", { class: "steps" });
  const select = (id) => {
    for (const item of steps.children) item.classList.toggle("on", item.dataset.stage === id);
    for (const g of box.querySelectorAll(".flow-stage")) {
      g.classList.toggle("flow-on", g.dataset.stage === id);
      g.classList.toggle("flow-dim", id !== null && g.dataset.stage !== id);
    }
    const item = steps.querySelector(`li[data-stage="${id}"]`);
    if (item) item.scrollIntoView({ block: "nearest", behavior: "smooth" });
  };
  for (const g of box.querySelectorAll(".flow-stage")) {
    g.setAttribute("tabindex", "0");
    g.setAttribute("role", "button");
    g.setAttribute("aria-label", g.querySelector(".flow-title").textContent);
    g.addEventListener("click", () => select(g.dataset.stage));
    g.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); select(g.dataset.stage); } });
  }
  put(steps, stages.map((stage) => {
    const [count, names] = here(stage.id);
    return el("li", { "data-stage": stage.id, onclick: () => select(stage.id) },
      el("h3", {}, stage.title, " ", el("span", { class: "q", style: "font-weight:400" }, stage.caption)),
      el("div", {}, stage.explain),
      el("div", { class: "here" }, el("b", {}, "In this app: "), count, names ? ". " : "", names));
  }));
  put(view(),
    el("div", { class: "hd", style: "margin-bottom:4px" }, el("h1", {}, "How this app works")),
    el("p", { class: "doc" }, "Every change in a triad-rs app takes the same path. A request becomes a typed command; ",
      el("span", { class: "mono" }, "decide"), " turns it into events; the events are appended to one log; and everything else (processes, read tables, queries, live pages) is fed from that log. Select a step to read what happens there and where it is in this app."),
    box,
    el("div", { style: "display:flex;gap:8px;margin-bottom:14px" },
      S.head ? link(H.trace(S.head), "btn pri", "Trace the newest event") : "",
      link("#model", "btn", "Read the model"), link("#streams", "btn", "Browse streams")),
    steps);
}

// What each step of the flow is called in this app.
function here(id) {
  const m = S.model;
  const aggs = m.aggregates || [], queries = m.queries || [], projections = m.projections || [], processes = m.processes || [];
  const commands = aggs.flatMap((a) => a.commands.map((c) => a.name + "." + c.name));
  const scenarios = aggs.reduce((n, a) => n + a.scenarios.length, 0);
  const list = (items, max = 8) => items.length > max ? items.slice(0, max).join(", ") + ` and ${items.length - max} more` : items.join(", ");
  switch (id) {
    case "request": {
      const json = aggs.filter((a) => S.routes[a.name]).map((a) => `${a.name} at ${S.routes[a.name]}`);
      const html = aggs.filter((a) => !S.routes[a.name] && S.forms[a.name]).map((a) => `${a.name} at ${S.forms[a.name]}`);
      const none = aggs.filter((a) => !S.routes[a.name] && !S.forms[a.name]).map((a) => a.name);
      return [`${aggs.length} aggregates`, [json.length ? "JSON: " + list(json) : "", html.length ? "forms: " + list(html) : "",
        none.length ? "processes only: " + list(none) : ""].filter(Boolean).join("; ")];
    }
    case "command": return [`${commands.length} commands`, list(commands)];
    case "decide": return [`${scenarios} scenarios test decide with no server`, "Open an aggregate in the Model tab to read them, with their code."];
    case "log": return [`${S.head} events stored`, "The Log tab shows them in order; each row links to its trace."];
    case "process": return [`${processes.length} processes`, list(processes.map((p) => p.name))];
    case "projection": return [`${projections.length} projections`, list(projections.map((p) => `${p.name} (${p.lifecycle})`))];
    case "read": return ["Their rows", list(projections.map((p) => `${p.name}: ${p.storage}`))];
    case "query": return [`${queries.length} queries`, list(queries.map((q) => q.name))];
    case "live": {
      const lives = queries.filter((q) => q.live);
      return [`${lives.length} live queries`, lives.length ? list(lives.map((q) => q.name)) : "None: pages read once."];
    }
    default: return ["", ""];
  }
}

// ---------------------------------------------------------------------------------------------
// Model: aggregates, processes, projections and queries, each with its scenarios and code.

function modelView(rest, params) {
  setTab("model");
  const m = S.model;
  const kinds = { process: m.processes || [], projection: m.projections || [], query: m.queries || [] };
  let kind = "aggregate", name = rest[0];
  if (rest.length > 1 && kinds[rest[0]]) { kind = rest[0]; name = rest[1]; }
  if (!name && m.aggregates.length) name = m.aggregates[0].name;
  const isOn = (k, n) => k === kind && n === name;
  const item = (k, n, sub) => el("a", { class: "qi", href: k === "aggregate" ? H.model(n) : H.model(n, k), "aria-current": isOn(k, n) ? "page" : null },
    el("span", { class: "mono b" }, n), sub ? el("span", { class: "mono q", style: "font-size:11px" }, sub) : "");
  const group = (title, items) => items.length ? [el("div", { class: "lbl" }, `${title} · ${items.length}`), items] : "";
  const nav = el("nav", { class: "box side2", "aria-label": "Model" },
    group("Aggregates", m.aggregates.map((a) => item("aggregate", a.name, via(a.name).short))),
    group("Processes", kinds.process.map((p) => item("process", p.name))),
    group("Projections", kinds.projection.map((p) => item("projection", p.name, `v${p.version} · ${p.lifecycle}`))),
    group("Queries", kinds.query.map((q) => item("query", q.name, "GET " + q.route))));
  const detail = el("section", { style: "min-width:0" });
  crumbs([["Model", "#model"], [name || "empty", null, true]], "/_triad/model");
  put(view(), el("div", { class: "ql" }, nav, detail));
  if (!name) { put(detail, el("div", { class: "box emp" }, "This model declares nothing yet.")); return; }
  if (kind === "aggregate") return showAggregate(detail, m.aggregates.find((a) => a.name === name), params);
  if (kind === "process") return showProcess(detail, kinds.process.find((p) => p.name === name));
  if (kind === "projection") return showProjection(detail, kinds.projection.find((p) => p.name === name));
  return showQuery(detail, kinds.query.find((q) => q.name === name));
}

const notFound = (what) => el("div", { class: "box emp" }, `No ${what} by that name in this model.`);

function showAggregate(box, agg, params) {
  if (!agg) return put(box, notFound("aggregate"));
  const base = S.routes[agg.name];
  const errors = Object.fromEntries(agg.errors.map((e) => [e.code, e]));
  const composer = el("div", { id: "composer" });
  put(box,
    el("div", { class: "hd" }, el("h1", { class: "mono" }, agg.name), el("span", { class: "tag" }, modeLabel(agg.persistence)),
      el("span", { class: "q" }, via(agg.name).long),
      el("span", { style: "margin-left:auto" }, link(H.streams(agg.name), "btn", "Streams"))),
    el("p", { class: "doc" }, agg.doc || ""),
    el("h3", {}, "Commands"),
    el("div", { class: "box" }, table("Commands", "minmax(160px,1fr) minmax(200px,1.6fr) 80px 70px", "620px",
      ["command", "emits · errors", el("span", { role: "columnheader", class: "r" }, "scenarios"), ""],
      agg.commands.map((c) => el("div", { class: "gr wrap", role: "row" },
        cell("", el("div", { class: "mono b cm" }, c.name), c.route ? el("div", { class: "mono q", style: "font-size:11px" }, c.route) : "", c.doc ? el("div", { class: "q" }, c.doc) : ""),
        cell("", c.emits.map((e) => el("span", { class: "tag ev", style: "margin:0 4px 4px 0;display:inline-block" }, e)),
          c.errors.map((code) => el("span", { class: "tag er", style: "margin:0 4px 4px 0;display:inline-block", title: (errors[code] || {}).hint || "" },
            code, errors[code] && errors[code].http ? " " + errors[code].http : ""))),
        cell("mono r q2", String(c.scenarios.length)),
        cell("r", base ? el("button", { type: "button", class: "btn sm", onclick: () => compose(composer, agg, c.name) }, "Try") : ""))))),
    composer,
    el("h3", {}, "Events"),
    el("div", { class: "box" }, table("Events", "minmax(180px,1fr) 60px minmax(200px,2fr)", "480px", ["event", "schema", "doc"],
      agg.events.map((e) => el("div", { class: "gr wrap", role: "row" }, cell("mono ev b", e.name), cell("mono q2", "v" + e.version), cell("q", e.doc || ""))))),
    agg.errors.length ? [el("h3", {}, "Errors"),
      el("div", { class: "box" }, table("Errors", "minmax(200px,1fr) 60px minmax(200px,2fr)", "480px", ["code", "status", "hint"],
        agg.errors.map((e) => el("div", { class: "gr wrap", role: "row" }, cell("mono er", e.code), cell("mono q2", String(e.http || 422)), cell("q", e.hint || "")))))] : "",
    agg.invariants.length ? [el("h3", {}, "Invariants"), el("div", { class: "box", style: "padding:6px 0" },
      agg.invariants.map((i) => el("div", { style: "padding:4px 12px" }, el("span", { class: "mono b" }, i.id), " ", el("span", { class: "q" }, i.doc))))] : "",
    el("h3", {}, `Scenarios · ${agg.scenarios.length}`),
    el("p", { class: "doc" }, "Given past events, when a command arrives, then these events or this error. They run against decide with no server or database: ",
      el("span", { class: "mono" }, "cargo triad check"), "."),
    agg.scenarios.map((sc) => scenarioCard(sc.name, sc.source, [
      ["given", sc.given.length ? sc.given.map((g) => el("span", { class: "mono ev", title: pretty(g) }, variant(g))) : el("span", { class: "q" }, "a new stream")],
      ...sc.steps.flatMap((step) => [
        ["when", el("span", { class: "mono cm", title: pretty(step.when) }, step.command)],
        ["then", step.then.flatMap((t) => t.phrases).map((ph) => el("span", {}, ph))],
      ]),
    ])));
  const tried = params && params.get("try");
  if (tried && base && agg.commands.some((c) => c.name === tried)) {
    compose(composer, agg, tried, params.get("id") || "").then(() => composer.scrollIntoView({ block: "start" }));
  }
}

// One scenario: given/when/then rows, and its code from the source file when the app runs from
// its workspace.
function scenarioCard(name, source, rows) {
  return el("div", { class: "scn" }, el("h4", {}, name),
    el("dl", { class: "gwt" }, rows.map(([term, value]) => [el("dt", {}, term), el("dd", {}, value)])),
    source ? codeDetails(source) : "");
}

function codeDetails(source) {
  const body = el("div");
  const details = el("details", {}, el("summary", {}, "Code · ", el("span", { class: "mono" }, source)), body);
  details.addEventListener("toggle", async () => {
    if (!details.open || body.dataset.loaded) return;
    body.dataset.loaded = "1";
    const result = await getJson("/_triad/source?at=" + enc(source));
    if (!result.ok) {
      put(body, el("p", { class: "q" }, (result.body && result.body.detail) || "Source is not available."));
      return;
    }
    const pre = el("pre", { class: "code" });
    pre.innerHTML = result.body.html; // escaped and highlighted by the server
    put(body, el("div", { class: "q", style: "font-size:11px;margin-top:4px" }, `lines ${result.body.start}–${result.body.end}`), pre);
  });
  return details;
}

function showProcess(box, process) {
  if (!process) return put(box, notFound("process"));
  put(box,
    el("div", { class: "hd" }, el("h1", { class: "mono" }, process.name), el("span", { class: "tag" }, "process")),
    el("p", { class: "doc" }, process.doc || ""),
    el("p", { class: "q2", style: "max-width:72em" }, "A process reacts to events in the log by sending commands. Each command it sends carries the event that caused it, so the Trace tab can follow the chain. Its commands go through decide like any other, and its actor is ",
      el("span", { class: "mono" }, "process:" + process.name), "."),
    el("div", { style: "display:flex;gap:8px;margin:8px 0" }, link(H.log({ process: process.name }), "btn", "Its events in the Log")),
    el("h3", {}, `Scenarios · ${process.scenarios.length}`),
    el("div", { class: "box", style: "padding:6px 0" }, process.scenarios.map((sc) => el("div", { style: "padding:4px 12px" }, typeof sc === "string" ? sc : sc.name))));
}

function showProjection(box, projection) {
  if (!projection) return put(box, notFound("projection"));
  const queries = (S.model.queries || []).filter((q) => q.projection === projection.name);
  put(box,
    el("div", { class: "hd" }, el("h1", { class: "mono pj" }, projection.name), el("span", { class: "tag" }, `v${projection.version}`),
      el("span", { class: "tag" }, projection.lifecycle), el("span", { class: "tag" }, projection.storage),
      el("span", { style: "margin-left:auto" }, link(H.projection(projection.name), "btn", "Status and rows"))),
    el("p", { class: "doc" }, projection.doc || ""),
    el("p", { class: "q2", style: "max-width:72em" }, "The projection runner reads the log in order and folds these events into rows. Drop the rows and they are rebuilt from the log."),
    el("h3", {}, "Reads"),
    el("div", { style: "display:flex;flex-wrap:wrap;gap:6px" }, projection.reads.map((r) => el("span", { class: "tag ev" }, r))),
    el("h3", {}, "Queries over it"),
    queries.length ? el("div", { style: "display:flex;flex-wrap:wrap;gap:8px" }, queries.map((q) => [link(H.query(q.name), "mono lk", q.name), q.live ? el("span", { class: "live" }, "live") : ""]))
      : el("p", { class: "q" }, "None."),
    projection.registered_at ? [el("h3", {}, "Registered"), codeDetails(projection.registered_at)] : "",
    el("h3", {}, `Scenarios · ${projection.scenarios.length}`),
    projection.scenarios.map((sc) => scenarioCard(sc.name, sc.source, [
      ["given", sc.given.map((g) => el("span", { class: "mono ev", title: pretty(g) }, variant(g)))],
      ["then", (sc.rows || []).map((r) => el("span", {}, el("span", { class: "mono" }, r.key), r.row ? " has a row" : " has no row"))
        .concat(sc.expect_error ? [el("span", {}, "the fold fails")] : [])],
    ])));
}

function showQuery(box, query) {
  if (!query) return put(box, notFound("query"));
  put(box,
    el("div", { class: "hd" }, el("h1", { class: "mono" }, query.name), el("span", { class: "tag" }, "GET"), el("span", { class: "mono q2" }, query.route),
      el("span", { class: "q" }, "reads"), link(H.model(query.projection, "projection"), "mono pj lk", query.projection), query.live ? el("span", { class: "live" }, "live") : "",
      el("span", { style: "margin-left:auto" }, link(H.query(query.name), "btn", "Run it"))),
    el("p", { class: "doc" }, query.doc || "", query.live ? " Live: an open page receives the row again over server-sent events whenever it changes." : ""),
    (query.params || []).length ? el("p", { class: "q2" }, "Parameters: ", query.params.map((p) => el("span", { class: "mono", style: "margin-right:8px", title: p.doc || null },
      p.name, p.required ? "" : "?", ": ", el("span", { class: "q" }, paramLabel(p))))) : "",
    el("h3", {}, `Scenarios · ${query.scenarios.length}`),
    query.scenarios.map((sc) => scenarioCard(sc.name, sc.source, [
      ["given", sc.given.length ? sc.given.map((g) => el("span", { class: "mono ev", title: pretty(g) }, variant(g))) : el("span", { class: "q" }, "no events")],
      ["when", el("span", { class: "mono" }, "GET " + Object.entries(sc.params || {}).reduce((path, [k, v]) => path.replace("{" + k + "}", v), query.route))],
      ["then", (sc.phrases || []).map((ph) => el("span", {}, ph))],
    ])));
}

// A starting body for a command, from its JSON Schema (serde's external tagging).
function resolve(schema, root) {
  if (schema && schema.$ref) {
    const name = schema.$ref.split("/").pop();
    return resolve((root.$defs || root.definitions || {})[name] || {}, root);
  }
  return schema || {};
}
function skeleton(schema, root, depth = 0) {
  schema = resolve(schema, root);
  if (depth > 6) return null;
  if ("default" in schema) return schema.default;
  if (schema.const !== undefined) return schema.const;
  if (schema.enum) return schema.enum[0];
  const options = schema.oneOf || schema.anyOf;
  if (options) return skeleton(options.find((s) => resolve(s, root).type !== "null") || options[0], root, depth + 1);
  const type = Array.isArray(schema.type) ? schema.type.find((t) => t !== "null") : schema.type;
  switch (type) {
    case "object": {
      const out = {};
      for (const [k, v] of Object.entries(schema.properties || {})) out[k] = skeleton(v, root, depth + 1);
      return out;
    }
    case "array": return [];
    case "integer": case "number": return schema.minimum ?? 0;
    case "boolean": return false;
    case "string": return "";
    default: return null;
  }
}
function commandBody(agg, name) {
  const schema = agg.schemas && agg.schemas.command;
  if (!schema) return { [name]: {} };
  for (const option of schema.oneOf || []) {
    const s = resolve(option, schema);
    if (s.enum && s.enum.includes(name)) return name;
    if (s.const === name) return name;
    if (s.properties && name in s.properties) return { [name]: skeleton(s.properties[name], schema) };
  }
  return { [name]: {} };
}

// Result of an HTTP call: method and url, status, timing, the body.
function resultBox(method, url, result) {
  return el("div", { class: "res box open", role: "region", "aria-label": "Result", "aria-live": "polite" },
    el("div", { class: "resh" }, el("span", { class: "mono" }, el("span", { class: "q2" }, method), " ", url),
      el("span", { class: "hc " + (result.ok ? "ok" : "bad") }, String(result.status || "failed")), el("span", { class: "mono q" }, `${result.ms} ms`)),
    el("div", { style: "padding:12px" }, typeof result.body === "string" ? el("pre", { class: "json" }, result.body || "(empty)") : jsonView(result.body)));
}

async function compose(box, agg, name, preset) {
  const base = S.routes[agg.name];
  const index = await streamIndex();
  const listId = "ids-" + agg.name;
  const id = el("input", { class: "inp", style: "width:220px", placeholder: "id", list: listId, value: preset || localStorage.getItem("triad.id." + agg.name) || "", "aria-label": "Stream id" });
  const ids = el("datalist", { id: listId }, streamsOf(index, agg.name).map((s) => el("option", { value: s.id }, `v${s.version} · ${s.last_event}`)));
  const version = el("input", { class: "inp", style: "width:200px", placeholder: "x-expected-version", "aria-label": "Expected version" });
  const key = el("input", { class: "inp", style: "width:200px", placeholder: "idempotency-key", "aria-label": "Idempotency key" });
  const body = el("textarea", { class: "inp", "aria-label": "Command body" }, pretty(commandBody(agg, name)));
  const out = el("div");
  const send = async () => {
    localStorage.setItem("triad.id." + agg.name, id.value);
    const headers = { "content-type": "application/json", "Datastar-Request": "true" };
    if (version.value) headers["x-expected-version"] = version.value;
    if (key.value) headers["idempotency-key"] = key.value;
    let url = `${base}/${enc(id.value)}/commands`;
    let payload = body.value;
    const command = agg.commands.find((item) => item.name === name);
    if (command && command.route && base) {
      const marker = command.route.indexOf("/{id}");
      const suffix = marker >= 0 ? command.route.slice(marker) : command.route;
      url = base + suffix.replaceAll("{id}", enc(id.value));
      try {
        const parsed = JSON.parse(body.value);
        if (parsed && typeof parsed === "object" && name in parsed) payload = JSON.stringify(parsed[name]);
      } catch (error) { /* keep the textarea text */ }
    }
    const result = await getJson(url, { method: "POST", headers, body: payload });
    S.streamsAt = 0;
    put(out, resultBox("POST", url, result),
      result.ok ? el("div", { style: "margin-top:8px;display:flex;gap:8px" }, link(H.stream(agg.name, id.value), "btn sm", "Open the stream"), link(H.log(), "btn sm", "Open the Log")) : "");
  };
  put(box, el("div", { class: "box open", style: "padding:12px;margin-top:12px" },
    el("div", { class: "hd", style: "margin-bottom:10px" }, el("h2", {}, "Send ", el("span", { class: "mono cm" }, name)),
      el("button", { type: "button", class: "btn sm", style: "margin-left:auto", onclick: () => box.replaceChildren() }, "Close")),
    el("div", { style: "display:flex;flex-wrap:wrap;gap:8px;margin-bottom:8px" }, id, ids, version, key), body,
    el("div", { style: "margin-top:8px" }, el("button", { type: "button", class: "btn pri", onclick: send }, "Send")), out));
  id.focus();
}

// ---------------------------------------------------------------------------------------------
// Streams: every aggregate, with the streams it owns in this database.

const PAGE = 25;

async function streamsView(rest, params, live) {
  setTab("streams");
  const index = await streamIndex(true);
  if (!live()) return;
  const aggs = S.model.aggregates;
  let agg = rest[0] || (aggs[0] && aggs[0].name);
  crumbs(agg ? [["Streams", "#streams"], [agg]] : [["Streams"]], "/_triad/streams");
  const hd = el("div", { class: "hd", style: "margin-bottom:12px" }, el("h1", {}, "Streams"),
    el("span", { class: "q" }, "Every aggregate the model declares, with the streams it owns in this database."));
  if (!index.ok) return put(view(), hd, storeDown(index, route));
  const counts = Object.fromEntries(index.body.aggregates.map((a) => [a.name, a.streams.length]));
  const cards = el("div", { class: "aggs", role: "group", "aria-label": "Aggregate" }, aggs.map((a) =>
    el("button", { type: "button", class: "agg", "aria-pressed": String(a.name === agg), onclick: () => { location.hash = H.streams(a.name); } },
      el("span", { class: "ah" }, el("span", { class: "mono b", style: "font-size:13px" }, a.name), el("span", { class: "tag" }, modeLabel(a.persistence)),
        el("span", { class: "mono q2", style: "margin-left:auto" }, plural(counts[a.name] || 0, "stream"))),
      el("span", { class: "q", style: "font-size:12px" }, a.doc || via(a.name).short))));
  if (!index.body.aggregates.some((a) => a.streams.length)) return put(view(), hd, cards, noEvents());
  if (!agg) return put(view(), hd, el("div", { class: "box emp" }, "This model declares no aggregate."));
  let q = params.get("q") || "", page = Number(params.get("page")) || 0;
  const all = streamsOf(index, agg);
  const body = el("div");
  const filter = el("input", { class: "inp", style: "width:200px", placeholder: all[0] ? all[0].id.slice(0, Math.max(3, all[0].id.length - 2)) : "id", value: q, "aria-label": `Filter ${agg} ids` });
  const count = el("span", { class: "q" });
  const draw = () => {
    const rows = all.filter((s) => s.id.includes(q.trim()));
    const pages = Math.max(1, Math.ceil(rows.length / PAGE));
    page = Math.min(page, pages - 1);
    const shown = rows.slice(page * PAGE, page * PAGE + PAGE);
    count.textContent = `${plural(rows.length, "stream")} · sorted by id`;
    const p = new URLSearchParams(); if (q) p.set("q", q); if (page) p.set("page", page); replaceParams(p);
    put(body,
      table(`${agg} streams`, "minmax(150px,1.3fr) 70px minmax(150px,1.2fr) minmax(170px,1fr) 90px", "720px",
        ["id", el("span", { role: "columnheader", class: "r" }, "version"), "last event", "updated", el("span", { role: "columnheader", class: "r" }, "log position")],
        [shown.map((s) => { const t = s.updated_at_ms || null; return el("div", { class: "gr", role: "row" },
          el("a", { role: "cell", class: "mono b lk", style: "font-size:12.5px", href: H.stream(agg, s.id) }, s.id),
          cell("mono r q2", String(s.version)), cell("mono ev", s.last_event),
          el("span", { role: "cell", title: stamp(t) }, el("span", {}, ago(t)), " ", el("span", { class: "mono q" }, t ? stamp(t) : "")),
          el("a", { role: "cell", class: "mono r lk q2", href: H.event(s.position) }, "#" + s.position)); }),
        all.length && !rows.length ? el("div", { style: "padding:14px 12px", class: "q" }, `No ${agg} id contains “${q}”. `,
          el("button", { class: "btn sm", type: "button", onclick: () => { q = ""; filter.value = ""; draw(); } }, "Clear filter")) : "",
        !all.length ? el("div", { style: "padding:14px 12px", class: "q" }, `No ${agg} stream has been written yet.`) : ""]),
      el("div", { style: "display:flex;align-items:center;gap:8px;padding:8px 12px", class: "q" },
        el("span", { class: "mono" }, rows.length ? `${page * PAGE + 1}–${Math.min(rows.length, page * PAGE + PAGE)} of ${rows.length}` : "0 of 0"),
        (index.body.aggregates.find((a) => a.name === agg) || {}).truncated ? el("span", {}, `· listed the first ${index.body.limit} streams only`) : "",
        el("span", { style: "margin-left:auto" }),
        el("button", { class: "btn sm", type: "button", disabled: page === 0, onclick: () => { page--; draw(); } }, "Previous"),
        el("button", { class: "btn sm", type: "button", disabled: page >= pages - 1, onclick: () => { page++; draw(); } }, `Next ${PAGE}`)));
  };
  filter.addEventListener("input", () => { q = filter.value; page = 0; draw(); });
  draw();
  put(view(), hd, cards, el("div", { class: "box" },
    el("div", { style: "display:flex;flex-wrap:wrap;gap:8px 12px;align-items:center;padding:8px 12px;border-bottom:1px solid var(--ln)" },
      el("h2", { class: "mono" }, agg), count,
      el("label", { style: "margin-left:auto;display:flex;align-items:center;gap:6px", class: "q" }, "Filter ids", filter)),
    body));
}

// ---------------------------------------------------------------------------------------------
// Stream: one instance's events as a timeline, each expandable in place.

async function streamView(rest, params, live) {
  setTab("streams");
  const [aggName, id] = rest;
  const url = `/_triad/streams/${enc(aggName || "")}/${enc(id || "")}`;
  crumbs([["Streams", "#streams"], [aggName, H.streams(aggName)], [id, null, true]], url);
  const result = await getJson(url);
  if (!live()) return;
  if (!result.ok) return put(view(), result.status === 503 ? storeDown(result, route) : problemBox(result));
  const b = result.body;
  const agg = S.model.aggregates.find((a) => a.name === aggName) || { events: [] };
  const records = b.records || [];
  const first = records[0], last = records[records.length - 1];
  const lastTime = last ? timeOf(last) : null;
  const askedAt = params.get("at");
  const state = { types: new Set(params.getAll("type")), order: params.get("order") === "old" ? "old" : "new", open: new Set(last ? [last.position] : []), from: null, to: null,
    at: askedAt == null || askedAt === "" ? null : Math.min(Math.max(0, parseInt(askedAt, 10) || 0), b.version) };
  const head = [
    el("div", { class: "mono q", style: "font-size:12px;margin-bottom:2px" }, aggName),
    el("div", { class: "hd", style: "margin-bottom:14px" }, el("h1", { class: "mono", style: "font-size:20px" }, id),
      el("span", { class: "tag" }, `version ${b.version}`), el("span", { class: "tag" }, modeLabel(b.persistence)),
      records.length ? el("span", { class: "q" }, plural(records.length, "event"), b.truncated ? " (more follow)" : "", " · first ", link(H.event(first.position), "lk mono", "#" + first.position),
        " · last ", link(H.event(last.position), "lk mono", "#" + last.position), lastTime ? ` · updated ${clock(lastTime)}Z` : "") : "",
      b.waiting_at != null ? el("span", { class: "pj", style: "display:flex;align-items:center;gap:6px" }, el("span", { class: "dotp", "aria-hidden": "true" }),
        `waiting at position ${b.waiting_at} for ${(Math.max(0, b.waiting_ms || 0) / 1000).toFixed(1)}s`) : "",
      el("span", { style: "margin-left:auto;display:flex;gap:8px" },
        link(H.log({ stream: `${aggName}/${id}` }), "btn", "Open in Log"),
        last ? link(H.trace(last.position), "btn", "Trace latest") : "")),
  ];
  if (!records.length && !b.version) {
    return put(view(), head, el("div", { class: "box emp" }, `No ${aggName} stream with id “${id}” in this store.`, link(H.streams(aggName), "btn", `All ${aggName} streams`)));
  }
  const stateBox = b.persistence === "state_stored" ? [el("div", { class: "lbl" }, `Current state · version ${b.version}`), b.state === null ? el("p", { class: "q" }, "No state row.") : jsonView(b.state), el("div", { style: "height:14px" })] : "";
  const catalog = agg.events.map((e) => e.name);
  for (const r of records) if (!catalog.includes(r.event_type)) catalog.push(r.event_type);
  const pills = el("span", { style: "display:contents" });
  const from = el("input", { id: "sfrom", class: "inp", style: "width:150px", placeholder: first ? stamp(timeOf(first)).slice(0, 16) : "2026-01-01 00:00" });
  const to = el("input", { id: "sto", class: "inp", style: "width:150px", placeholder: "now" });
  const summary = el("span", { class: "q" });
  const seg = el("div", { class: "seg", role: "group", "aria-label": "Order", style: "margin-left:auto" });
  const list = el("ol", { class: "tl" });
  const draw = () => {
    put(pills, catalog.map((name) => { const n = records.filter((r) => r.event_type === name).length;
      return el("button", { type: "button", class: "pill", "aria-pressed": String(state.types.has(name)), disabled: n === 0,
        onclick: () => { state.types.has(name) ? state.types.delete(name) : state.types.add(name); draw(); } }, name, el("span", { class: "n" }, String(n))); }));
    put(seg, [["new", "Newest first"], ["old", "Oldest first"]].map(([k, label]) =>
      el("button", { type: "button", "aria-pressed": String(state.order === k), onclick: () => { state.order = k; draw(); } }, label)));
    let rows = records.filter((r) => (!state.types.size || state.types.has(r.event_type)) && inRange(timeOf(r), state.from, state.to));
    if (state.order === "new") rows = rows.slice().reverse();
    summary.textContent = `${rows.length} of ${plural(records.length, "event")} · ${state.order === "new" ? "newest at the top" : "oldest at the top"}`;
    const p = new URLSearchParams(); for (const t of state.types) p.append("type", t); if (state.order === "old") p.set("order", "old");
    if (state.at != null) p.set("at", String(state.at)); replaceParams(p);
    put(list, rows.map((r) => timelineRow(r, state, draw)),
      rows.length ? "" : el("li", { class: "q", style: "padding:12px 8px" }, "No event of this stream matches these filters."));
  };
  const onTime = () => { state.from = parseWhen(from.value); state.to = parseWhen(to.value); draw(); };
  from.addEventListener("change", onTime); to.addEventListener("change", onTime);
  // Time travel: evolve is pure, so the state at version N is a replay of the first N events.
  const travelOut = el("div", {});
  const slider = el("input", { type: "range", id: "travel", min: "0", max: String(b.version), value: String(state.at ?? b.version), "aria-label": "Version", style: "flex:1;min-width:160px" });
  const travelLabel = el("span", { class: "mono q" });
  const showAt = async (n) => {
    state.at = n; slider.value = String(n); travelLabel.textContent = `v${n} of ${b.version}`; draw();
    const r = await getJson(`${url}/at/${n}`);
    if (!live() || state.at !== n) return;
    if (!r.ok) return put(travelOut, problemBox(r));
    const ev = r.body.event;
    put(travelOut, el("p", { class: "q" }, ev ? ["After event ", String(r.body.version), " ", el("span", { class: "mono ev" }, ev.event_type)] : "Before the first event: the initial state."), jsonView(r.body.state));
  };
  slider.addEventListener("input", () => showAt(parseInt(slider.value, 10) || 0));
  const travelBox = b.version ? el("div", { class: "box", style: "padding:10px 12px;margin-bottom:10px" },
    el("div", { style: "display:flex;align-items:center;gap:10px" }, el("label", { class: "lbl", for: "travel", style: "margin:0" }, "State at version"),
      el("button", { type: "button", class: "btn sm", "aria-label": "Previous version", onclick: () => showAt(Math.max(0, (state.at ?? b.version) - 1)) }, "◀"),
      slider,
      el("button", { type: "button", class: "btn sm", "aria-label": "Next version", onclick: () => showAt(Math.min(b.version, (state.at ?? b.version) + 1)) }, "▶"),
      travelLabel),
    travelOut) : "";
  draw();
  if (state.at != null) showAt(state.at);
  else { travelLabel.textContent = `v${b.version} of ${b.version}`; put(travelOut, el("p", { class: "q" }, "Move the slider to replay the state at any version.")); }
  put(view(), head, stateBox, travelBox,
    el("div", { class: "box", style: "display:flex;flex-wrap:wrap;gap:8px 10px;align-items:center;padding:8px 12px;margin-bottom:10px" },
      el("span", { class: "q", style: "margin-right:2px" }, "Event type"), pills,
      el("span", { style: "margin-left:auto;display:flex;flex-wrap:wrap;gap:6px;align-items:center" },
        el("label", { class: "q", for: "sfrom" }, "From"), from, el("label", { class: "q", for: "sto" }, "to"), to)),
    el("div", { style: "display:flex;align-items:center;gap:10px;margin:14px 0 6px" }, el("h2", {}, "Timeline"), summary, seg),
    list);
}
const inRange = (t, from, to) => (from == null || (t != null && t >= from)) && (to == null || (t != null && t <= to));

function metaList(r, extra = []) {
  const t = timeOf(r);
  const proc = processOf(r.meta);
  return el("dl", { class: "meta" },
    el("dt", {}, "event id"), el("dd", {}, link(H.event(r.position), "lk", r.event_id)),
    el("dt", {}, "stream"), el("dd", {}, link(H.stream(r.aggregate, r.stream_id), "lk", streamName(r)), ` v${r.stream_version}`),
    el("dt", {}, "position"), el("dd", {}, "#" + r.position),
    el("dt", {}, "actor"), el("dd", {}, r.meta.actor ? link(H.log({ actor: r.meta.actor }), "lk", r.meta.actor) : el("span", { class: "q" }, "anonymous")),
    proc ? [el("dt", {}, "process"), el("dd", {}, link(H.log({ process: proc }), "lk", proc))] : "",
    el("dt", {}, "tenant"), el("dd", {}, r.meta.tenant ? link(H.log({ tenant: r.meta.tenant }), "lk", r.meta.tenant) : el("span", { class: "q" }, "—")),
    el("dt", {}, "correlation"), el("dd", {}, r.meta.correlation_id ? link(H.log({ correlation: r.meta.correlation_id }), "lk", r.meta.correlation_id) : el("span", { class: "q" }, "—")),
    el("dt", {}, "causation"), el("dd", {}, r.meta.causation_id ? el("span", { class: "mono" }, r.meta.causation_id) : el("span", { class: "cm" }, "a command")),
    extra,
    el("dt", {}, "schema"), el("dd", {}, "v" + r.schema_version),
    el("dt", {}, "recorded"), el("dd", {}, stamp(t)));
}

function timelineRow(r, state, draw) {
  const open = state.open.has(r.position);
  const toggle = () => { open ? state.open.delete(r.position) : state.open.add(r.position); draw(); };
  return el("li", {},
    el("div", { class: "tlr" },
      el("button", { type: "button", class: "chev", "aria-expanded": String(open), "aria-label": `${open ? "Collapse" : "Expand"} event #${r.position}`, onclick: toggle }, svg(CHEVRON)),
      el("span", { class: "dot", "aria-hidden": "true" }),
      el("span", { class: "mono q" }, "v" + r.stream_version), link(H.event(r.position), "mono lk q2", "#" + r.position),
      el("span", { class: "mono q" }, clock(timeOf(r))), link(H.event(r.position), "mono ev b", r.event_type),
      el("span", { class: "mono q pv" }, preview(r.payload)), link(H.trace(r.position), "lk q", "trace")),
    open ? el("div", { class: "tld open" },
      el("div", {}, el("div", { class: "lbl" }, `Payload · schema v${r.schema_version}`), jsonView(r.payload)),
      el("div", {}, el("div", { class: "lbl" }, "Metadata"), metaList(r),
        el("div", { style: "display:flex;gap:8px;margin-top:12px" }, link(H.event(r.position), "btn sm", "Open event"),
          link(H.trace(r.position), "btn sm", "Trace"), copyButton("Copy JSON", () => pretty(r.payload), "btn sm")))) : "");
}

// ---------------------------------------------------------------------------------------------
// Event: one event, its metadata, what it updated, and what it caused.

async function eventView(rest, params, live) {
  setTab("events");
  const position = rest[0];
  crumbs([["Events", "#events"], ["#" + position, null, true]], `/_triad/trace/${position}`);
  const result = await getJson(`/_triad/trace/${enc(position)}`);
  if (!live()) return;
  if (!result.ok) return put(view(), result.status === 503 ? storeDown(result, route) : problemBox(result));
  const t = result.body;
  const events = t.events;
  const at = events.findIndex((e) => e.focus);
  const e = events[at];
  const byId = Object.fromEntries(events.map((x) => [x.event_id, x]));
  const cause = e.meta.causation_id ? byId[e.meta.causation_id] : null;
  const effects = [];
  for (let i = at + 1; i < events.length && events[i].depth > e.depth; i++) effects.push(events[i]);
  const time = timeOf(e);
  crumbs([["Events", "#events"], [e.event_type, H.log({ type: e.event_type })], ["#" + e.position, null, true]], `/_triad/trace/${position}`);
  const proc = e.process;
  put(view(),
    el("div", { class: "hd" }, el("h1", { class: "mono ev", style: "font-size:20px" }, e.event_type), el("span", { class: "mono q2" }, "#" + e.position),
      el("span", { class: "q" }, "on"), link(H.stream(e.aggregate, e.stream_id), "mono lk b", streamName(e)), el("span", { class: "mono q2" }, "v" + e.stream_version),
      time ? el("span", { class: "q" }, "· recorded " + stamp(time)) : "",
      el("span", { style: "margin-left:auto;display:flex;gap:8px" }, copyButton("Copy JSON", () => pretty(e.payload)),
        link(H.log({ after: Math.max(0, e.position - 50), open: e.position }), "btn", "Show in Log"))),
    el("nav", { "aria-label": "Related", class: "strip" },
      link(H.stream(e.aggregate, e.stream_id), "", el("span", { class: "q" }, "stream"), el("span", { class: "mono" }, streamName(e))),
      link(H.trace(e.position), "", el("span", { class: "q" }, "trace"), el("span", { class: "mono" }, plural(events.length, "event"))),
      e.meta.correlation_id ? link(H.log({ correlation: e.meta.correlation_id }), "", el("span", { class: "q" }, "correlation"), el("span", { class: "mono" }, e.meta.correlation_id)) : "",
      cause ? link(H.event(cause.position), "", el("span", { class: "q" }, "cause"), el("span", { class: "mono" }, "#" + cause.position + " ", el("span", { class: "ev" }, cause.event_type)))
        : el("a", { href: "#effects" }, el("span", { class: "q" }, "cause"), el("span", { class: "mono cm" }, e.meta.causation_id ? "outside the trace window" : "a command")),
      el("a", { href: "#effects", onclick: (ev) => { ev.preventDefault(); $("effects").scrollIntoView({ behavior: "smooth" }); } },
        el("span", { class: "q" }, "effects"), el("span", { class: "mono" }, plural(effects.length, "event")))),
    el("div", { class: "split", style: "margin-top:16px" },
      el("section", {}, el("div", { class: "lbl", style: "display:flex;justify-content:space-between" }, el("span", {}, `Payload · schema v${e.schema_version}`),
        el("span", { class: "mono" }, `${JSON.stringify(e.payload).length} bytes as JSON`)), jsonView(e.payload)),
      el("section", {}, el("div", { class: "lbl" }, "Metadata"), el("div", { class: "box", style: "padding:12px" },
        metaList(e, e.commands.length ? [el("dt", {}, "command"), el("dd", { class: "cm" }, e.commands.join(" / "))] : [])),
        el("div", { class: "lbl", style: "margin-top:14px" }, "Flow"),
        el("div", { class: "box eflow", style: "padding:10px 12px" },
          e.commands.length ? [el("span", { class: "cm mono" }, e.commands.join(" / ")), el("span", { class: "q" }, proc ? `sent by ${proc}, emitted` : "emitted")] : "",
          el("span", { class: "ev mono b" }, e.event_type),
          e.projections.length ? [el("span", { class: "q" }, "updated"), e.projections.map((p) => link(H.projection(p.name), "pj mono lk", p.name))] : el("span", { class: "q" }, "· no projection reads it"),
          e.queries.length ? [el("span", { class: "q" }, "read by"), e.queries.map((q) => [link(H.query(q.name), "mono lk", q.name), q.live ? el("span", { class: "live" }, "live") : ""])] : ""))),
    el("h2", { id: "effects", style: "margin:24px 0 8px" }, "Caused by this event ", el("span", { class: "q", style: "font-weight:400" }, `${plural(effects.length, "event")}, by causation`)),
    effects.length ? el("div", { class: "box" }, effects.map((x) => { const dt = timeOf(x);
      return el("div", { class: "eff" }, el("span", { class: "mono q2" }, "#" + x.position),
        el("span", { class: "mono q" }, dt != null && time != null ? `+${dt - time} ms` : ""),
        el("span", { class: "mono ev b", style: { paddingLeft: (x.depth - e.depth - 1) * 18 + "px" } }, x.event_type),
        link(H.stream(x.aggregate, x.stream_id), "mono lk", `${streamName(x)} v${x.stream_version}`),
        el("span", { class: "q" }, x.process ? ["process ", el("span", { class: "q2" }, x.process), " sent "] : "sent ", el("span", { class: "cm mono" }, x.commands.join(" / ") || "a command")),
        link(H.event(x.position), "lk q", "open")); }))
      : el("div", { class: "box emp q" }, "Nothing in the log names this event as its cause."));
}

// ---------------------------------------------------------------------------------------------
// Log and Events: the loaded part of the global log, filtered by field values, a search, and a
// range of minutes. Log is in position order; Events groups by event type, from the catalog.

const FIELDS = {
  "event type": { key: "type", value: (r) => r.event_type },
  aggregate: { key: "aggregate", value: (r) => r.aggregate },
  stream: { key: "stream", value: (r) => streamName(r) },
  actor: { key: "actor", value: (r) => r.meta.actor || "anonymous" },
  tenant: { key: "tenant", value: (r) => r.meta.tenant || "—" },
  process: { key: "process", value: (r) => processOf(r.meta) || "—" },
  correlation: { key: "correlation", value: (r) => r.meta.correlation_id || "—" },
};
const FIELD_BY_KEY = Object.fromEntries(Object.entries(FIELDS).map(([name, f]) => [f.key, name]));
const BUCKETS = 24;

async function eventsView(kind, params, live) {
  setTab(kind);
  const isLog = kind === "log";
  crumbs([[isLog ? "Log" : "Events"]], "/_triad/log");
  const st = {
    records: [], low: 0, high: 0, head: 0, lag: null,
    filters: [], q: params.get("q") || "", r0: -1, r1: -1, open: new Set(), live: false, fresh: new Set(), projections: [],
  };
  for (const [key, value] of params) if (FIELD_BY_KEY[key]) st.filters.push({ f: FIELD_BY_KEY[key], v: value });
  if (params.get("open")) st.open.add(Number(params.get("open")));

  const first = await getJson("/_triad/log?limit=1");
  if (!live()) return;
  const hd = el("div", { class: "hd", style: "margin-bottom:12px" }, el("h1", {}, isLog ? "Log" : "Events"),
    el("span", { class: "q" }, isLog ? "The global log in position order. Every event on every stream." : "Every event by type, from the catalog the model declares."));
  if (!first.ok) return put(view(), hd, storeDown(first, route));
  st.head = first.body.head; S.head = st.head;
  if (!st.head) return put(view(), hd, noEvents());
  const after = params.has("after") ? Math.max(0, Number(params.get("after")) || 0) : Math.max(0, st.head - 200);
  const load = async (from, limit) => {
    const result = await getJson(`/_triad/log?after=${from}&limit=${limit}`);
    if (!result.ok) return null;
    st.head = result.body.head; S.head = st.head;
    st.lag = result.body;
    return result.body.records;
  };
  const merge = (records, markFresh) => {
    const known = new Set(st.records.map((r) => r.position));
    for (const r of records) if (!known.has(r.position)) { st.records.push(r); if (markFresh) st.fresh.add(r.position); }
    st.records.sort((a, b) => a.position - b.position);
    st.low = st.records.length ? st.records[0].position : after;
    st.high = st.records.length ? st.records[st.records.length - 1].position : after;
  };
  merge(await load(after, 200) || [], false);
  // A correlation link names events that may be far older than the loaded page: look them up
  // in the store, page by page, and merge them in.
  for (const want of st.filters.filter((x) => x.f === "correlation" && x.v !== "—")) {
    let from = 0;
    for (;;) {
      const page = await getJson(`/_triad/log?correlation=${enc(want.v)}&after=${from}&limit=500`);
      if (!page.ok) break;
      merge(page.body.records, false);
      if (page.body.next == null) break;
      from = page.body.next;
    }
  }
  const projections = await getJson("/_triad/projections");
  st.projections = projections.ok ? projections.body : [];
  if (!live()) return;

  // The frame stays; the parts inside it redraw.
  const fromInput = el("input", { class: "inp", style: "width:90px", "aria-label": "From position" });
  const older = el("button", { class: "btn sm", type: "button" }, "Older 100");
  const newer = el("button", { class: "btn sm", type: "button" }, "Newer");
  const jump = el("button", { class: "btn sm", type: "button" }, "Jump to head");
  const headLabel = el("span", { class: "mono b" });
  const catalogRow = el("div", { class: "box", style: "display:flex;flex-wrap:wrap;gap:6px 8px;align-items:center;padding:10px 12px;margin-bottom:10px" });
  const side = el("aside", { class: "side box", "aria-label": "Fields" });
  const fbar = el("div", { class: "fbar box" });
  const search = el("input", { class: "inp", style: "flex:1;min-width:0;border:0;background:none;padding:0", "aria-label": "Search payloads, streams and ids", placeholder: "search payload, stream or id", value: st.q });
  const pills = el("span", { style: "display:contents" });
  const hist = el("div", { class: "hist box" });
  const status = el("div", { class: "status", style: "margin:10px 0 8px", role: "status" });
  const rows = el("div", { class: "box scroll" });

  const matches = (r, withRange = true) => {
    for (const name of Object.keys(FIELDS)) {
      const want = st.filters.filter((x) => x.f === name);
      if (want.length && !want.some((x) => x.v === FIELDS[name].value(r))) return false;
    }
    if (st.q) {
      const needle = st.q.toLowerCase();
      const hay = [JSON.stringify(r.payload), streamName(r), r.event_id, r.event_type, r.meta.correlation_id || "", r.meta.actor || ""].join(" ").toLowerCase();
      if (!hay.includes(needle)) return false;
    }
    if (withRange && st.r0 >= 0 && buckets) {
      const t = timeOf(r);
      const lo = Math.min(st.r0, st.r1 < 0 ? st.r0 : st.r1), hi = Math.max(st.r0, st.r1);
      const start = buckets.start + lo * buckets.width, end = buckets.start + (hi + 1) * buckets.width;
      if (t == null || t < start || t >= end) return false;
    }
    return true;
  };
  let buckets = null;
  const has = (f, v) => st.filters.some((x) => x.f === f && x.v === v);
  const toggle = (f, v) => () => {
    st.filters = has(f, v) ? st.filters.filter((x) => !(x.f === f && x.v === v)) : st.filters.concat([{ f, v }]);
    draw();
  };
  const syncUrl = () => {
    const p = new URLSearchParams();
    for (const x of st.filters) p.append(FIELDS[x.f].key, x.v);
    if (st.q) p.set("q", st.q);
    if (params.has("after")) p.set("after", after);
    replaceParams(p);
    setCrumbUrl("/_triad/log" + (p.toString() ? "?" + p : ""));
  };

  const drawControls = () => {
    fromInput.value = "#" + (st.low || 0);
    headLabel.textContent = "#" + st.head;
    older.disabled = st.low <= 1;
    newer.disabled = st.high >= st.head;
  };
  const drawFacets = () => {
    const groups = Object.keys(FIELDS).map((name) => {
      const counts = new Map();
      for (const r of st.records) { const v = FIELDS[name].value(r); counts.set(v, (counts.get(v) || 0) + 1); }
      for (const x of st.filters) if (x.f === name && !counts.has(x.v)) counts.set(x.v, 0);
      const vals = [...counts.entries()].sort((a, b) => b[1] - a[1]).slice(0, name === "stream" || name === "correlation" ? 6 : 8);
      return { name, vals };
    });
    put(side, groups.map((g) => el("div", {}, el("div", { class: "lbl", style: "margin:0 0 4px" }, g.name),
      g.vals.map(([v, n]) => el("button", { type: "button", class: "fv", "aria-pressed": String(has(g.name, v)), onclick: toggle(g.name, v) },
        el("span", { class: "mono" }, v), el("span", { class: "mono q" }, String(n)))))));
    put(fbar, el("span", { class: "q" }, "Fields"), groups.map((g) => [el("span", { class: "mono q", style: "margin-left:6px" }, g.name),
      g.vals.slice(0, 2).map(([v, n]) => el("button", { type: "button", class: "pill", "aria-pressed": String(has(g.name, v)), onclick: toggle(g.name, v) }, v, el("span", { class: "n" }, String(n))))]));
    if (!isLog) {
      const declared = S.model.aggregates.flatMap((a) => a.events.map((e) => e.name));
      const names = [...new Set(declared.concat(st.records.map((r) => r.event_type)))];
      put(catalogRow, el("span", { class: "q", style: "margin-right:4px" }, "Event type"),
        names.map((v) => { const n = st.records.filter((r) => r.event_type === v).length;
          return el("button", { type: "button", class: "pill", "aria-pressed": String(has("event type", v)), disabled: n === 0 && !has("event type", v), onclick: toggle("event type", v) }, v, el("span", { class: "n" }, String(n))); }));
    }
    put(pills, st.filters.map((x) => el("span", { class: "pill f" }, el("span", { class: "q" }, x.f + ":"), x.v,
        el("button", { type: "button", class: "px", "aria-label": `Remove ${x.f} ${x.v}`, onclick: toggle(x.f, x.v) }, svg(CROSS)))),
      st.filters.length || st.q ? el("button", { type: "button", class: "btn sm", onclick: clearAll }, "Clear") : "");
  };
  const per = (w) => w === 60000 ? "minute" : w < 60000 ? `${w / 1000} s` : w < 3600000 ? `${w / 60000} minutes` : w < 86400000 ? `${w / 3600000} h` : `${w / 86400000} d`;
  const tick = (ms) => buckets && buckets.width < 60000 ? new Date(ms).toISOString().slice(11, 19) : buckets && buckets.width >= 86400000 ? new Date(ms).toISOString().slice(5, 10) : minute(ms);
  const drawHistogram = () => {
    const times = st.records.map((r) => timeOf(r)).filter((t) => t != null);
    if (!times.length) { buckets = null; hist.hidden = true; return; }
    hist.hidden = false;
    const max = Math.max(...times), min = Math.min(...times);
    const steps = [1, 5, 10, 30, 60, 300, 600, 1800, 3600, 10800, 21600, 43200, 86400].map((x) => x * 1000);
    const width = steps.find((w) => w * BUCKETS > max - min) || Math.ceil((max - min + 1) / BUCKETS / 86400000) * 86400000;
    const end = Math.floor(max / width) * width + width;
    buckets = { start: end - BUCKETS * width, width };
    const counts = new Array(BUCKETS).fill(0);
    for (const r of st.records) {
      if (!matches(r, false)) continue;
      const t = timeOf(r);
      if (t == null || t < buckets.start) continue;
      counts[Math.min(BUCKETS - 1, Math.floor((t - buckets.start) / width))]++;
    }
    const top = Math.max(1, ...counts);
    const lo = Math.min(st.r0, st.r1 < 0 ? st.r0 : st.r1), hi = Math.max(st.r0, st.r1);
    const label = st.r0 < 0 ? `all loaded · ${tick(buckets.start)}–${tick(end)}` : `${tick(buckets.start + lo * width)}–${tick(buckets.start + (hi + 1) * width)}`;
    const pick = (i) => () => {
      if (st.r0 < 0) { st.r0 = i; st.r1 = -1; }
      else if (i === st.r0 && st.r1 < 0) { st.r0 = -1; }
      else if (st.r1 < 0) st.r1 = i;
      else { st.r0 = i; st.r1 = -1; }
      draw();
    };
    put(hist,
      el("div", { style: "display:flex;flex-wrap:wrap;align-items:center;gap:10px;margin-bottom:6px" },
        el("span", { class: "q" }, "Events per " + per(width)), el("span", { class: "mono q2" }, label),
        st.r0 >= 0 ? el("button", { class: "btn sm", type: "button", onclick: () => { st.r0 = -1; st.r1 = -1; draw(); } }, "Clear range") : "",
        el("span", { class: "q", style: "margin-left:auto" }, "Click a bar to set the range, a second bar to extend it")),
      el("div", { class: "bars", role: "group", "aria-label": "Time histogram" }, counts.map((n, i) => {
        const on = st.r0 >= 0 && i >= lo && i <= hi;
        return el("button", { type: "button", class: "bar", "aria-pressed": String(on), "aria-label": `${tick(buckets.start + i * width)}, ${plural(n, "event")}`, onclick: pick(i) },
          el("span", { style: { height: n ? Math.max(4, (n / top) * 100) + "%" : "2px" } }));
      })),
      el("div", { class: "axis mono q" }, [0, 6, 12, 18, 24].map((i) => el("span", {}, tick(buckets.start + i * width)))));
  };
  // The quiet line above the table: head, what is loaded, projection lag, an open gap, live tail.
  const drawStatus = (shown) => {
    const behind = st.projections.filter((p) => p.active && p.lag > 0);
    const current = st.projections.filter((p) => p.active && p.lag === 0).length;
    const waiting = st.lag && st.lag.waiting_at != null;
    put(status,
      el("span", {}, "head ", el("b", { class: "mono", style: "color:var(--tx)" }, "#" + st.head)),
      el("span", {}, `loaded ${st.records.length} of ${st.head}`, shown !== st.records.length ? ` · ${shown} match` : ""),
      st.projections.length ? el("span", {}, "projection lag ", behind.length
        ? [el("span", { class: "pj" }, behind.map((p) => `${p.name} ${p.lag} behind`).join(", ")), current ? `, ${current} current` : ""]
        : "0 · all current") : el("span", { class: "q" }, "projection lag: no projection checkpoints"),
      waiting ? el("span", { class: "pj", style: "display:flex;align-items:center;gap:6px" }, el("span", { class: "dotp", "aria-hidden": "true" }),
        `waiting at position ${st.lag.waiting_at} for ${(Math.max(0, st.lag.waiting_ms || 0) / 1000).toFixed(1)}s`) : "",
      el("button", { type: "button", class: "sw", style: "margin-left:auto", "aria-pressed": String(st.live), onclick: toggleLive },
        el("span", { class: "tr", "aria-hidden": "true" }), `Live tail ${st.live ? "on" : "off"}`));
  };
  const drawRows = () => {
    let list = st.records.filter((r) => matches(r)).reverse();
    if (!isLog) {
      const order = S.model.aggregates.flatMap((a) => a.events.map((e) => e.name));
      const rank = (t) => { const i = order.indexOf(t); return i < 0 ? order.length : i; };
      list = list.slice().sort((a, b) => rank(a.event_type) - rank(b.event_type) || b.position - a.position);
    }
    const capped = list.slice(0, 500);
    const cols = isLog ? "24px 64px 40px 100px minmax(130px,.9fr) minmax(130px,.9fr) minmax(160px,1.4fr) minmax(120px,.8fr)"
      : "24px minmax(140px,.9fr) 56px 40px 100px minmax(130px,.9fr) minmax(160px,1.4fr) minmax(120px,.8fr)";
    const head = isLog ? ["", "position", "trace", "time", "stream", "event type", "payload", "metadata"]
      : ["", "event type", "position", "trace", "time", "stream", "payload", "metadata"];
    put(rows, el("div", { class: "gt", role: "table", "aria-label": "Events", style: `--cols: ${cols}; --minw: 900px` },
      el("div", { class: "gh", role: "row" }, head.map((h) => el("span", { role: "columnheader" }, h))),
      capped.map((r) => logRow(r, isLog, st, draw)),
      list.length > capped.length ? el("div", { class: "q", style: "padding:10px 12px" }, `Showing the newest 500 of ${list.length}. Add a filter to narrow them.`) : "",
      list.length ? "" : el("div", { class: "emp" }, el("span", {}, "No loaded event matches these filters."),
        el("button", { class: "btn sm", type: "button", onclick: clearAll }, "Clear filters"),
        st.low > 1 ? el("button", { class: "btn sm", type: "button", onclick: loadOlder }, "Load older") : "")));
    st.fresh.clear();
    return list.length;
  };
  const draw = () => {
    drawControls(); drawFacets(); drawHistogram();
    const shown = drawRows();
    drawStatus(shown);
    syncUrl();
  };
  const clearAll = () => { st.filters = []; st.q = ""; search.value = ""; st.r0 = -1; st.r1 = -1; draw(); };
  const loadOlder = async () => {
    const from = Math.max(0, st.low - 1 - 100);
    const records = await load(from, Math.max(1, st.low - 1 - from));
    if (records) merge(records, false);
    draw();
  };
  // At most four pages a call: a busy log is followed, not downloaded whole.
  const loadNewer = async (markFresh) => {
    for (let pages = 0; pages < 4; pages++) {
      const records = await load(st.high, 500);
      if (!records) return;
      merge(records, markFresh);
      if (records.length < 500) return;
    }
  };
  // The tail stops itself after two quiet minutes, like the /_triad/x tail.
  const QUIET_MS = 120000;
  let timer = null, quietSince = 0;
  const toggleLive = () => {
    st.live = !st.live;
    if (timer) { clearInterval(timer); timer = null; }
    quietSince = Date.now();
    if (st.live) timer = setInterval(async () => {
      const before = st.records.length;
      await loadNewer(true);
      if (st.records.length !== before) quietSince = Date.now();
      else if (Date.now() - quietSince > QUIET_MS) { toggleLive(); return; }
      const p = await getJson("/_triad/projections");
      if (p.ok) st.projections = p.body;
      if (st.records.length !== before) draw(); else { drawControls(); drawStatus(st.records.filter((r) => matches(r)).length); }
    }, 1500);
    draw();
  };
  onLeave(() => { if (timer) clearInterval(timer); });
  older.addEventListener("click", loadOlder);
  newer.addEventListener("click", async () => { await loadNewer(false); draw(); });
  jump.addEventListener("click", () => { location.hash = isLog ? "#log" : "#events"; route(); });
  fromInput.addEventListener("change", () => { const n = Number(fromInput.value.replace("#", "")); if (Number.isFinite(n)) { const p = new URLSearchParams(location.hash.split("?")[1] || ""); p.set("after", Math.max(0, n - 1)); location.hash = `#${kind}?${p}`; } });
  let typing = null;
  search.addEventListener("input", () => { clearTimeout(typing); typing = setTimeout(() => { st.q = search.value.trim(); draw(); }, 150); });

  put(view(), hd,
    el("div", { class: "box", style: "display:flex;flex-wrap:wrap;gap:8px 12px;align-items:center;padding:8px 12px;margin-bottom:10px" },
      el("span", { class: "q" }, "Position"), el("label", { class: "q", style: "display:flex;gap:6px;align-items:center" }, "from", fromInput),
      el("span", { class: "q" }, "to head"), headLabel,
      el("span", { style: "margin-left:auto;display:flex;gap:6px" }, older, newer, jump)),
    isLog ? "" : catalogRow,
    el("div", { class: "lv" }, side,
      el("section", { style: "min-width:0" }, fbar,
        el("div", { class: "qbar" }, el("label", { style: "display:flex;align-items:center;gap:8px;flex:1 1 260px;min-width:0", class: "q" }, svg(SEARCH), search), pills),
        hist, status, rows)));
  draw();
  if (st.open.size) { const row = document.querySelector(`[data-position="${[...st.open][0]}"]`); if (row) row.scrollIntoView({ block: "center" }); }
}

function logRow(r, isLog, st, draw) {
  const open = st.open.has(r.position);
  const toggle = () => { open ? st.open.delete(r.position) : st.open.add(r.position); draw(); };
  const proc = processOf(r.meta);
  const metaLine = [r.meta.actor || "anonymous", proc, r.meta.tenant].filter(Boolean).join(" · ");
  const chev = el("button", { type: "button", class: "chev", "aria-expanded": String(open), "aria-label": `${open ? "Collapse" : "Expand"} #${r.position}`, onclick: toggle }, svg(CHEVRON));
  const pos = el("span", { class: "mono q2" + (isLog ? " b" : "") }, "#" + r.position);
  const trace = link(H.trace(r.position), "lk q", "trace");
  trace.setAttribute("aria-label", `Trace for #${r.position}`);
  const time = el("span", { class: "mono q" }, clock(timeOf(r)));
  const stream = link(H.stream(r.aggregate, r.stream_id), "mono lk", streamName(r));
  const type = link(H.event(r.position), "mono ev" + (isLog ? "" : " b"), r.event_type);
  const pv = el("span", { class: "mono q", style: "font-size:11.5px" }, preview(r.payload));
  const mt = el("span", { class: "mono q", style: "font-size:11.5px" }, metaLine);
  const cells = isLog ? [chev, pos, trace, time, stream, type, pv, mt] : [chev, type, pos, trace, time, stream, pv, mt];
  return el("div", { role: "rowgroup", class: st.fresh.has(r.position) ? "rin" : "", "data-position": r.position },
    el("div", { class: "gr", role: "row" }, cells),
    open ? el("div", { class: "xd open" }, jsonView(r.payload), metaList(r)) : "");
}

// ---------------------------------------------------------------------------------------------
// Trace: one event's chain by causation, with what each step updated and who read it.

async function traceView(rest, params, live) {
  setTab("trace");
  const position = rest[0];
  if (!position) {
    crumbs([["Trace"]], "/_triad/trace/{position}");
    const input = el("input", { class: "inp", style: "width:110px", inputmode: "numeric", placeholder: "position", "aria-label": "Log position" });
    const go = (e) => { e.preventDefault(); const n = input.value.replace("#", "").trim(); if (n) location.hash = H.trace(n); };
    const log = await getJson("/_triad/log?limit=1");
    if (!live()) return;
    return put(view(),
      el("div", { class: "hd", style: "margin-bottom:4px" }, el("h1", {}, "Trace")),
      el("p", { class: "doc" }, "An event remembers the event that caused it (", el("span", { class: "mono" }, "causation_id"),
        "), set when a process sends a command in reaction. The trace walks up to the event a person caused, then down to everything that followed, and shows which read tables and queries each event reaches."),
      el("form", { class: "box", style: "display:flex;flex-wrap:wrap;gap:8px;align-items:center;padding:10px 12px", onsubmit: go },
        el("label", { class: "q", style: "display:flex;gap:6px;align-items:center" }, "Position", input),
        el("button", { type: "submit", class: "btn pri" }, "Trace"),
        log.ok && log.body.head ? link(H.trace(log.body.head), "btn", `Newest event #${log.body.head}`) : el("span", { class: "q" }, "The log is empty.")));
  }
  crumbs([["Trace", "#trace"], ["#" + position, null, true]], `/_triad/trace/${position}`);
  const result = await getJson(`/_triad/trace/${enc(position)}`);
  if (!live()) return;
  if (!result.ok) return put(view(), result.status === 503 ? storeDown(result, route) : problemBox(result));
  const t = result.body;
  // A long trace comes in pages: `next` is where the following page starts.
  const more = async () => {
    const page = await getJson(`/_triad/trace/${enc(position)}?from=${t.next}`);
    if (!live()) return;
    if (!page.ok) return put(view(), problemBox(page));
    t.events = t.events.concat(page.body.events);
    t.next = page.body.next;
    paint();
  };
  const paint = () => {
    const events = t.events;
    const root = events[0];
    const times = events.map((e) => timeOf(e));
    const t0 = times[0];
    const span = t0 == null ? 0 : Math.max(0, ...times.map((x) => (x == null ? 0 : x - t0)));
    const streams = new Set(events.map(streamName));
    const tally = (items) => { const m = new Map(); for (const x of items) m.set(x, (m.get(x) || 0) + 1); return [...m.entries()]; };
    const focusType = (events.find((e) => e.focus) || {}).event_type;
    const commands = tally(events.map((e) => e.commands.join(" / ")).filter(Boolean));
    const types = tally(events.map((e) => e.event_type));
    const projections = [...new Set(events.flatMap((e) => e.projections.map((p) => p.name)))];
    const processes = [...new Set(events.map((e) => e.process).filter(Boolean))];
    const queries = new Map(); for (const e of events) for (const q of e.queries) queries.set(q.name, q);
    const children = (e) => events.filter((x) => x.meta.causation_id === e.event_id).length;
    let focus = Number(position);
    const list = el("div");
    const draw = () => put(list, events.map((e, i) => {
      const f = e.position === focus;
      const ms = times[i] != null && t0 != null ? times[i] - t0 : null;
      const cause = e.meta.causation_id ? events.find((x) => x.event_id === e.meta.causation_id) : null;
      return el("div", { class: "tn" + (f ? " f" : "") },
        el("div", { class: "trl" + (e.depth ? " rail" : ""), style: { paddingLeft: e.depth * 22 + "px", "--gx": (e.depth * 22 - 10) + "px" } },
          el("div", { class: "trt" },
            el("button", { type: "button", class: "nb", "aria-pressed": String(f), "aria-label": `Focus #${e.position} ${e.event_type}`, onclick: () => { focus = e.position; draw(); } },
              el("span", { class: "nd", "aria-hidden": "true" })),
            link(H.event(e.position), "mono lk q2", "#" + e.position), link(H.event(e.position), "mono ev b", e.event_type),
            link(H.stream(e.aggregate, e.stream_id), "mono lk", streamName(e)), el("span", { class: "mono q" }, "v" + e.stream_version)),
          el("div", { class: "trd" },
            e.commands.length ? el("span", {}, el("span", { class: "q" }, "command "), el("span", { class: "cm mono" }, e.commands.join(" / "))) : "",
            el("span", {}, el("span", { class: "q" }, "by "), el("span", { class: "mono" }, e.process ? `process ${e.process}` : (e.meta.actor || "an anonymous request"))),
            e.projections.length ? el("span", {}, el("span", { class: "q" }, "updated "), e.projections.map((p, j) => [j ? ", " : "", link(H.projection(p.name), "pj mono lk", p.name)]))
              : el("span", { class: "q" }, "no projection reads it"),
            e.queries.length ? el("span", {}, el("span", { class: "q" }, "read by "), e.queries.map((q, j) => [j ? ", " : "", link(H.query(q.name), "mono lk", q.name), q.live ? [" ", el("span", { class: "live" }, "live")] : ""])) : ""),
          f ? el("div", { class: "trx open" },
            link(H.stream(e.aggregate, e.stream_id), "btn sm", "Stream"),
            e.commands.length ? link(H.model(e.aggregate), "btn sm", "Command") : "",
            e.projections.length ? link(H.projection(e.projections[0].name), "btn sm", "Projection rows") : "",
            e.queries.length ? link(H.query(e.queries[0].name), "btn sm", "Query") : "",
            cause ? link(H.event(cause.position), "btn sm", `Cause #${cause.position}`) : "",
            link(H.event(e.position), "btn sm", `Effects ${children(e)}`),
            link(H.event(e.position), "btn sm", "Open event")) : ""),
        el("div", { class: "tbar" }, el("span", { style: { marginLeft: span && ms != null ? (ms / span) * 240 + "px" : "0", width: "14px" } }),
          el("span", { class: "mono q" }, ms != null ? `+${ms} ms` : "")));
    }));
    draw();
    const third = (n) => Math.round((span * n) / 4);
    put(view(),
      el("div", { class: "hd", style: "margin-bottom:4px" }, el("h1", {}, "Trace"),
        root.meta.correlation_id ? [el("span", { class: "q" }, "correlation"), link(H.log({ correlation: root.meta.correlation_id }), "mono lk", root.meta.correlation_id)] : "",
        el("span", { class: "q" }, `· ${plural(events.length, "event")} · ${plural(streams.size, "stream")}${t0 != null ? ` · ${span} ms` : ""} · root`),
        link(H.event(root.position), "mono lk", `#${root.position} ${root.event_type}`),
        el("span", { style: "margin-left:auto", class: "q" }, "Opened from ", link(H.event(position), "mono lk fc", "#" + position))),
      !t.complete ? el("p", { class: "q", style: "margin:4px 0 0" }, "Its first cause is not in this log.") : "",
      el("div", { class: "flow4 box", "aria-label": "Flow summary" },
        el("div", {}, el("div", { class: "lbl" }, "Commands"), commands.length ? commands.map(([c, n]) => el("span", { class: "cm mono" }, c + (n > 1 ? ` ×${n}` : ""))) : el("span", { class: "q" }, "—")),
        el("div", {}, el("div", { class: "lbl" }, "Events"), types.map(([c, n]) => el("span", { class: "ev mono" + (c === focusType ? " fcx" : "") }, c + (n > 1 ? ` ×${n}` : "")))),
        el("div", {}, el("div", { class: "lbl" }, "Projections"), projections.length ? projections.map((p) => link(H.projection(p), "pj mono lk", p)) : el("span", { class: "q" }, "none")),
        el("div", {}, el("div", { class: "lbl" }, "Processes · queries"), processes.map((p) => link(H.model(p, "process"), "mono lk", p)),
          [...queries.values()].map((q) => link(H.query(q.name), "mono lk", q.name, q.live ? [" ", el("span", { class: "live" }, "live")] : "")),
          !processes.length && !queries.size ? el("span", { class: "q" }, "none") : "")),
      el("div", { class: "box", style: "margin-top:12px" },
        el("div", { class: "trh" }, el("span", { class: "q" }, "event, by causation"),
          t0 != null ? el("div", { class: "axis2 mono q" }, el("span", {}, "0 ms"), el("span", {}, third(1)), el("span", {}, third(2)), el("span", {}, third(3)), el("span", {}, `${span} ms`)) : el("span", {})),
        list),
      t.next != null ? el("p", {}, el("button", { type: "button", class: "btn", onclick: more }, `Load the events after ${t.events.length}`)) : "");
  };
  paint();
}

// ---------------------------------------------------------------------------------------------
// Queries: each declared query, with an id picker for parameters that name a stream.

// Which aggregate a query parameter names: the mounted route the query sits under; else a name
// like `order_id` or `order`; else the path segment before it (`/products/{sku}` is Product).
function paramAggregate(query, param) {
  const aggs = S.model.aggregates.map((a) => a.name);
  if (param.id_of && aggs.includes(param.id_of)) return param.id_of;
  const snake = (name) => name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
  const kebabPlural = (name) => { const k = snake(name).replace(/_/g, "-"); return k.endsWith("y") ? k.slice(0, -1) + "ies" : k.endsWith("s") ? k + "es" : k + "s"; };
  const token = "{" + param.name + "}";
  if (query.route.includes(token)) {
    for (const [aggregate, base] of Object.entries(S.routes)) if (query.route.startsWith(base + "/" + token)) return aggregate;
  }
  const byName = aggs.find((a) => param.name === snake(a) + "_id" || param.name === snake(a));
  if (byName) return byName;
  const segments = query.route.split("/");
  const at = segments.indexOf(token);
  if (at > 0) { const bySegment = aggs.find((a) => kebabPlural(a) === segments[at - 1]); if (bySegment) return bySegment; }
  const projection = (S.model.projections || []).find((p) => p.name === query.projection);
  const owners = new Set((projection ? projection.reads : []).map((r) => r.split(".")[0]));
  if (owners.size === 1 && param.name === "id") return [...owners][0];
  return null;
}

// A typed parameter's schema (`QueryDecl::param_type`), read for the input and the label.
function paramKind(param) {
  const schema = param.schema || {};
  const choices = Array.isArray(schema.enum) ? schema.enum.filter((v) => typeof v === "string")
    : Array.isArray(schema.oneOf) ? schema.oneOf.map((v) => v.const).filter((v) => typeof v === "string") : [];
  if (choices.length) return { kind: "choice", choices };
  const type = Array.isArray(schema.type) ? schema.type.find((t) => t !== "null") : schema.type;
  return { kind: type || "text", format: schema.format };
}
function paramLabel(param) {
  if (param.id_of) return `id of ${param.id_of}`;
  if (!param.schema) return "text";
  const k = paramKind(param);
  if (k.kind === "choice") return "one of " + k.choices.join(", ");
  return k.format ? `${k.kind} (${k.format})` : k.kind;
}

async function queriesView(rest, params, live) {
  setTab("queries");
  const queries = S.model.queries || [];
  const name = rest[0] || (queries[0] && queries[0].name);
  crumbs(name ? [["Queries", "#queries"], [name, null, true]] : [["Queries"]], null);
  if (!queries.length) return put(view(), el("div", { class: "hd", style: "margin-bottom:12px" }, el("h1", {}, "Queries")), el("div", { class: "box emp" }, "This model has no queries."));
  const query = queries.find((q) => q.name === name);
  const nav = el("nav", { class: "box side2", "aria-label": "Declared queries" }, el("div", { class: "lbl" }, `Declared queries · ${queries.length}`),
    queries.map((q) => el("a", { class: "qi", href: H.query(q.name), "aria-current": q.name === name ? "page" : null },
      el("span", { class: "mono b" }, q.name), el("span", { class: "mono q", style: "font-size:11px" }, "GET " + q.route))));
  const detail = el("section", { style: "min-width:0" });
  put(view(), el("div", { class: "ql" }, nav, detail));
  if (!query) return put(detail, notFound("query"));
  const index = await streamIndex();
  if (!live()) return;
  const values = {};
  const fields = (query.params || []).map((param) => {
    values[param.name] = params.get(param.name) || "";
    const aggregate = paramAggregate(query, param);
    const ids = aggregate ? streamsOf(index, aggregate) : [];
    if (aggregate && ids.length) {
      if (!values[param.name]) values[param.name] = ids[ids.length - 1].id;
      return idPicker(param, aggregate, ids, values);
    }
    const k = paramKind(param);
    const set = (e) => { values[param.name] = e.target.value; };
    const choices = k.kind === "choice" ? k.choices : k.kind === "boolean" ? ["true", "false"] : null;
    const input = choices
      ? el("select", { class: "inp", style: "width:180px", "aria-label": param.name, onchange: set },
        el("option", { value: "" }, param.required ? "pick one" : "any"), choices.map((c) => el("option", { value: c, selected: c === values[param.name] }, c)))
      : el("input", { class: "inp", style: "width:180px", value: values[param.name], placeholder: param.required ? "required" : "optional", "aria-label": param.name,
        type: k.kind === "integer" || k.kind === "number" ? "number" : null, step: k.kind === "integer" ? "1" : k.kind === "number" ? "any" : null, oninput: set });
    return el("label", { class: "fld", title: param.doc || null }, el("span", { class: "lbl" }, param.name, el("span", { class: "mono" }, param.required ? "" : " · optional", " · ", paramLabel(param))), input);
  });
  const out = el("div");
  const run = async () => {
    let path = query.route;
    const extra = new URLSearchParams();
    for (const param of query.params || []) {
      const value = values[param.name];
      const token = "{" + param.name + "}";
      if (path.includes(token)) path = path.replace(token, enc(value));
      else if (value) extra.set(param.name, value);
    }
    const url = extra.toString() ? path + "?" + extra : path;
    const shared = new URLSearchParams(); for (const [k, v] of Object.entries(values)) if (v) shared.set(k, v); replaceParams(shared);
    const result = await getJson(url);
    S.runs[query.name] = (S.runs[query.name] || 0) + 1;
    put(out, queryResult(url, result, S.runs[query.name]));
  };
  put(detail,
    el("div", { class: "hd" }, el("h1", { class: "mono" }, query.name), el("span", { class: "tag mono" }, "GET"), el("span", { class: "mono q2" }, query.route),
      el("span", { class: "q" }, "reads"), link(H.projection(query.projection), "pj mono lk", query.projection), query.live ? el("span", { class: "live" }, "live") : "",
      el("span", { style: "margin-left:auto" }, link(H.model(query.name, "query"), "btn sm", "Scenarios"))),
    el("p", { class: "q", style: "margin:4px 0 14px" }, query.doc || `Reads ${query.projection}.`),
    el("div", { class: "box", style: "padding:12px" },
      el("div", { style: "display:flex;flex-wrap:wrap;gap:12px 16px;align-items:flex-end" }, fields,
        el("button", { type: "button", class: "btn pri", style: "height:30px", onclick: run }, "Run query"))),
    out);
  setCrumbUrl("GET " + query.route);
  if ((query.params || []).every((p) => !p.required || values[p.name])) run();
}

function idPicker(param, aggregate, ids, values) {
  const labelId = "pick-" + param.name;
  let open = false, filter = "";
  const box = el("div", { class: "pick" });
  const close = (e) => { if (open && !e.composedPath().includes(box)) { open = false; draw(); } };
  document.addEventListener("click", close);
  onLeave(() => document.removeEventListener("click", close));
  const draw = () => {
    const current = ids.find((s) => s.id === values[param.name]);
    const shown = ids.filter((s) => s.id.includes(filter)).slice(0, 50);
    const input = el("input", { class: "inp", style: "width:100%", placeholder: `filter ${aggregate} ids`, "aria-label": "Filter ids", value: filter,
      oninput: (e) => { filter = e.target.value; const pos = e.target.selectionStart; draw(); const again = box.querySelector("input"); again.focus(); again.setSelectionRange(pos, pos); } });
    put(box,
      el("button", { type: "button", class: "pkb", "aria-haspopup": "listbox", "aria-expanded": String(open), "aria-labelledby": labelId, onclick: () => { open = !open; draw(); if (open) box.querySelector("input").focus(); } },
        el("span", { class: "mono b" }, values[param.name] || "pick an id"), current ? el("span", { class: "mono q" }, "v" + current.version) : "",
        svg('<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" style="margin-left:auto"><path d="m2 4 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>')),
      open ? el("div", { class: "pop open" }, input,
        el("div", { role: "listbox", "aria-label": `${aggregate} ids`, style: "margin-top:6px;max-height:200px;overflow:auto" },
          shown.map((s) => el("button", { type: "button", role: "option", "aria-selected": String(s.id === values[param.name]), class: "opt",
            onclick: () => { values[param.name] = s.id; open = false; draw(); } }, el("span", { class: "mono b" }, s.id), el("span", { class: "mono q" }, `v${s.version} · ${s.last_event}`)))),
        el("div", { class: "q", style: "font-size:11px;margin-top:6px" }, `${shown.length} of ${plural(ids.length, aggregate + " id")}`)) : "");
  };
  draw();
  return el("div", { class: "fld" }, el("span", { class: "lbl", id: labelId }, param.name, " ", el("span", { class: "mono" }, `· ${aggregate} id`)), box);
}

function queryResult(url, result, runs) {
  const body = result.body;
  const head = el("div", { class: "resh" }, el("span", { class: "mono" }, el("span", { class: "q2" }, "GET"), " ", url),
    el("span", { class: "hc " + (result.ok ? "ok" : "bad") }, String(result.status || "failed")), el("span", { class: "mono q" }, `${result.ms} ms`),
    el("span", { class: "q", style: "margin-left:auto" }, `ran ${plural(runs, "time")} this session`));
  if (!result.ok && result.status === 404 && (body === "" || body === null)) {
    return el("div", { class: "res box open", role: "region", "aria-label": "Result", "aria-live": "polite" }, head,
      el("div", { style: "padding:12px" }, el("p", { class: "er b", style: "margin:0 0 6px" }, "Nothing answers this route"),
        el("p", { class: "q", style: "margin:0" }, "The model declares this query, but this app does not serve it as JSON. A query is mounted with ",
          el("span", { class: "mono" }, "Api::query"), " or ", el("span", { class: "mono" }, "Api::query_route"), "; a web page may still read it with ",
          el("span", { class: "mono" }, "Runtime::query"), ".")));
  }
  if (!result.ok) {
    return el("div", { class: "res box open", role: "region", "aria-label": "Result", "aria-live": "polite" }, head,
      el("div", { class: "split", style: "padding:12px;grid-template-columns:minmax(0,1fr) minmax(0,1fr)" },
        el("div", {}, el("p", { class: "er b", style: "margin:0 0 6px" }, (body && body.title) || `HTTP ${result.status}`),
          el("p", { class: "q", style: "margin:0" }, (body && (body.detail || "")) || "", body && body.hint ? [" ", body.hint] : "")),
        typeof body === "string" ? el("pre", { class: "json" }, body) : jsonView(body)));
  }
  const records = Array.isArray(body) ? body : (body && typeof body === "object" ? (Object.values(body).find((v) => Array.isArray(v) && v.every((x) => x && typeof x === "object")) || [body]) : []);
  const objects = records.filter((x) => x && typeof x === "object" && !Array.isArray(x));
  const cols = [...new Set(objects.slice(0, 50).flatMap((x) => Object.keys(x).filter((k) => typeof x[k] !== "object" || x[k] === null)))].slice(0, 6);
  const grid = objects.length && cols.length ? el("div", { class: "box" }, table("Rows", cols.map(() => "minmax(90px,1fr)").join(" "), cols.length * 100 + "px", cols,
    objects.slice(0, 100).map((x) => el("div", { class: "gr", role: "row" }, cols.map((c) => cell("mono", x[c] === undefined ? "" : String(x[c]))))))) : el("p", { class: "q" }, "Nothing tabular in this answer.");
  return el("div", { class: "res box open", role: "region", "aria-label": "Result", "aria-live": "polite" }, head,
    el("div", { class: "split", style: "padding:12px;grid-template-columns:minmax(0,1.2fr) minmax(0,1fr)" }, grid,
      typeof body === "string" ? el("pre", { class: "json" }, body) : jsonView(body)));
}

// ---------------------------------------------------------------------------------------------
// Projections: position, lag, holder, leftover versions, events set aside, and the rows.

async function projectionsView(rest, params, live) {
  setTab("projections");
  crumbs(rest[0] ? [["Projections", "#projections"], [rest[0], null, true]] : [["Projections"]], "/_triad/projections");
  const [result, log] = await Promise.all([getJson("/_triad/projections"), getJson("/_triad/log?limit=1")]);
  if (!live()) return;
  const head = log.ok ? log.body.head : 0;
  const hd = el("div", { class: "hd", style: "margin-bottom:12px" }, el("h1", {}, "Projections"),
    el("span", { class: "q" }, "Read models built from the log. Head is ", el("span", { class: "mono q2" }, "#" + head), "."));
  if (!result.ok) return put(view(), hd, result.status === 503 ? storeDown(result, route) : problemBox(result));
  const metas = result.body;
  if (!metas.length) {
    const declared = S.model.projections || [];
    return put(view(), hd, el("div", { class: "box emp" }, el("span", {}, "No projection has stored a checkpoint yet."),
      declared.length ? el("span", { class: "q" }, `${plural(declared.length, "projection")} declared: `, declared.map((p, i) => [i ? ", " : "", link(H.model(p.name, "projection"), "mono lk", p.name)])) : ""));
  }
  const active = metas.filter((m) => m.active);
  const selected = metas.find((m) => m.name === rest[0] && m.active) || metas.find((m) => m.name === rest[0]) || active[0] || metas[0];
  const behind = active.filter((m) => m.lag > 0).length;
  hd.append(el("span", { class: "status", style: "margin-left:auto;padding:3px 10px" }, el("span", {}, `${active.length - behind} current`),
    behind ? el("span", { class: "pj" }, `${behind} behind`) : "", metas.length - active.length ? el("span", {}, `${metas.length - active.length} inactive`) : ""));
  const mx = Math.max(1, ...metas.map((m) => m.lag));
  const status = el("div", { class: "box" }, table("Projections", "minmax(150px,1.2fr) 60px 74px 80px minmax(130px,1fr) minmax(130px,1fr) minmax(110px,.9fr) 90px", "960px",
    ["name", el("span", { role: "columnheader", class: "r" }, "version"), "active", el("span", { role: "columnheader", class: "r" }, "position"), "lag", "holder", "stale versions", el("span", { role: "columnheader", class: "r" }, "set aside")],
    metas.map((m) => el("div", { class: "pr" + (m === selected ? " sel" : ""), role: "row" },
      el("a", { role: "cell", class: "pn", href: H.projection(m.name), "aria-current": m === selected ? "true" : null }, el("span", { class: "mono b" }, m.name)),
      cell("mono r q2", "v" + m.version), cell("mono" + (m.active ? "" : " q"), m.active ? "yes" : "no"), cell("mono r", "#" + m.position),
      el("span", { role: "cell", class: "lag" }, el("span", { class: "lt" }, el("span", { style: { width: (m.lag / mx) * 100 + "%" } })),
        el("span", { class: "mono " + (m.lag ? "lagon" : "q") }, m.lag ? `${m.lag} behind` : "0")),
      cell("mono q2", m.holder || "—"), cell("mono q2", (m.stale_versions || []).length ? m.stale_versions.map((v) => "v" + v).join(", ") : "—"),
      cell("mono r " + (m.set_aside.length ? "er b" : "q"), String(m.set_aside.length))))));
  const waiting = log.ok && log.body.waiting_at != null;
  const rowsBox = el("div");
  put(view(), hd, status, rowsBox);
  const rowsBase = `/_triad/projections/${enc(selected.name)}/rows?version=${selected.version}&limit=${PAGE}`;
  setCrumbUrl(rowsBase);
  const index = await streamIndex();
  if (!live()) return;
  const declared = (S.model.projections || []).find((p) => p.name === selected.name);
  const readsFrom = new Set((declared ? declared.reads : []).map((r) => r.split(".")[0]));
  const owner = (key) => { for (const a of readsFrom) if (streamsOf(index, a).some((s) => s.id === key)) return a; return ownerOf(index, key); };
  const show = (v) => v === null || v === undefined ? "—" : typeof v === "object" ? JSON.stringify(v) : String(v);
  // Keyset pages from the store: `starts` holds the key each page read after, so Previous goes back.
  const starts = [""];
  let q = "", rows = null;
  const body = el("div");
  const filter = el("input", { class: "inp", style: "width:200px", placeholder: "key or value", "aria-label": `Search ${selected.name} rows` });
  const draw = async () => {
    const after = starts[starts.length - 1];
    rows = await getJson(rowsBase + (after ? "&after=" + enc(after) : "") + (q ? "&q=" + enc(q) : ""));
    if (!live()) return;
    const list = rows.ok ? rows.body.rows : [];
    const scalar = (c) => list.every((r) => !r.row || typeof r.row !== "object" || r.row[c] === null || typeof r.row[c] !== "object");
    const cols = [...new Set(list.flatMap((r) => r.row && typeof r.row === "object" ? Object.keys(r.row) : ["value"]))]
      .sort((a, b) => Number(scalar(b)) - Number(scalar(a))).slice(0, 6);
    const first = (starts.length - 1) * PAGE;
    put(body,
      table(`${selected.name} rows`, `minmax(140px,1fr) ${cols.map(() => "minmax(90px,1fr)").join(" ")}`, "640px", ["key", ...cols],
        [list.map((r) => { const a = owner(r.key); return el("div", { class: "gr", role: "row" },
          a ? el("a", { role: "cell", class: "mono lk b", href: H.stream(a, r.key) }, r.key) : cell("mono b", r.key),
          cols.map((c) => cell("mono", show(r.row && typeof r.row === "object" ? r.row[c] : r.row)))); }),
        list.length ? "" : el("div", { class: "q", style: "padding:14px 12px" },
          rows.ok ? (q ? `No row contains “${q}”.` : "No rows yet.") : ((rows.body && rows.body.detail) || "Rows are not available."))]),
      el("div", { style: "display:flex;align-items:center;gap:8px;padding:8px 12px", class: "q" },
        el("span", { class: "mono" }, list.length ? `rows ${first + 1}–${first + list.length}` : ""),
        el("span", { style: "margin-left:auto" }),
        el("button", { class: "btn sm", type: "button", disabled: starts.length === 1, onclick: () => { starts.pop(); draw(); } }, "Previous"),
        el("button", { class: "btn sm", type: "button", disabled: !(rows.ok && rows.body.next_after), onclick: () => { starts.push(rows.body.next_after); draw(); } }, `Next ${PAGE}`)));
  };
  let typing = null;
  filter.addEventListener("input", () => { clearTimeout(typing); typing = setTimeout(() => { q = filter.value.trim(); starts.length = 1; draw(); }, 200); });
  draw();
  put(rowsBox,
    el("div", { class: "hd", style: "margin:22px 0 8px" }, el("h2", { class: "mono pj" }, selected.name), el("span", { class: "tag" }, "v" + selected.version),
      el("span", { class: "q" }, `${selected.storage || "document"} · in key order · each key links to the stream that owns it`),
      waiting ? el("span", { class: "pj mono", style: "display:flex;align-items:center;gap:6px;font-size:12px" }, el("span", { class: "dotp", "aria-hidden": "true" }),
        `waiting at position ${log.body.waiting_at} for ${((log.body.waiting_ms || 0) / 1000).toFixed(1)}s`) : "",
      el("span", { style: "margin-left:auto;display:flex;gap:8px" }, filter, link(H.model(selected.name, "projection"), "btn sm", "Model and scenarios"))),
    el("div", { class: "box" }, body),
    selected.set_aside.length ? [el("h2", { style: "margin:22px 0 8px" }, "Set aside ", el("span", { class: "q", style: "font-weight:400" }, "events this version could not fold; later events of the same stream wait behind them")),
      el("div", { class: "box" }, table("Set aside", "80px minmax(140px,1fr) minmax(140px,1fr) 90px minmax(200px,2fr)", "720px", ["position", "stream", "event type", "status", "message"],
        selected.set_aside.map((a) => el("div", { class: "gr", role: "row" }, el("a", { role: "cell", class: "mono lk", href: H.event(a.position) }, "#" + a.position),
          cell("mono", a.stream_id), cell("mono ev", a.event_type), cell("mono er", a.status), cell("q", a.message || "")))))] : "");
}

// ---------------------------------------------------------------------------------------------
// Components: the gallery the app serves itself, in a frame. The tour is a real page now.

function frameView(name) {
  return () => {
    setTab(name);
    crumbs([["Components"]], "/_triad/components");
    put(view(), el("iframe", { class: "gallery", title: "Component gallery", src: "/_triad/components" }));
  };
}

// ---------------------------------------------------------------------------------------------
// Start.

(async () => {
  if (redirectWalkthrough()) return;
  let m = await getJson("/_triad/model");
  if (!m.ok) m = await getJson("/model");
  const [r, log, web] = await Promise.all([getJson("/_triad/routes"), getJson("/_triad/log?limit=1"), getJson("/_triad/web/features")]);
  if (web.ok && Array.isArray(web.body)) S.forms = Object.fromEntries(web.body.map((x) => [x.aggregate, x.base]));
  S.model = m.body;
  S.routes = r.ok ? Object.fromEntries(r.body.map((x) => [x.aggregate, x.base])) : {};
  S.head = log.ok ? log.body.head : 0;
  $("title").textContent = S.model.app;
  document.title = `triad · ${S.model.app}`;
  route();
})();

// The Components tab appears when the app serves a triad-rs-web component gallery (debug builds).
fetch("/_triad/components", { method: "HEAD" })
  .then((response) => { if (response.ok) $("components-tab").hidden = false; })
  .catch(() => {});
