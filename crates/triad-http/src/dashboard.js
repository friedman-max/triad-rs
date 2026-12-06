"use strict";
const $ = (id) => document.getElementById(id);
const el = (tag, attrs = {}, ...children) => {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") node.className = v; else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v);
  }
  for (const child of children.flat(Infinity)) node.append(child instanceof Node ? child : String(child ?? ""));
  return node;
};
// replaceChildren with nested arrays flattened, as el does.
const put = (node, ...children) => node.replaceChildren(...children.flat(Infinity).map((c) => c instanceof Node ? c : String(c ?? "")));
const pretty = (value) => JSON.stringify(value, null, 2);
let model = null, routes = {}, forms = {}, current = null, stages = [], head = 0;
const variant = (value) => value && typeof value === "object" ? Object.keys(value)[0] : String(value);
const TABS = () => [...document.querySelectorAll("nav button")].map((b) => b.dataset.tab);

async function getJson(url, options) {
  const response = await fetch(url, options);
  const text = await response.text();
  let body; try { body = JSON.parse(text); } catch { body = text; }
  return { ok: response.ok, status: response.status, body };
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
  const variant = schema.oneOf || schema.anyOf;
  if (variant) return skeleton(variant.find((s) => resolve(s, root).type !== "null") || variant[0], root, depth + 1);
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

// How commands reach an aggregate: a JSON route (triad-http), forms (a triad-web feature), or
// neither, when only processes and server code send them.
function via(name) {
  if (routes[name]) return { short: "JSON · " + routes[name],
    long: `Commands arrive as JSON: POST ${routes[name]}/{id}/commands.` };
  if (forms[name]) return { short: "forms · " + forms[name],
    long: `Commands arrive from this app's HTML forms: POST ${forms[name]}/{id}/commands/{Command}.` };
  return { short: "processes only",
    long: "No HTTP route sends its commands: processes or server code do." };
}

function renderNav() {
  const nav = $("aggregates");
  nav.replaceChildren(el("h4", {}, `Aggregates (${model.aggregates.length})`));
  for (const agg of model.aggregates) {
    const link = el("a", { href: "#" + agg.name, class: agg.name === current ? "on" : "", title: via(agg.name).long,
      onclick: (e) => { e.preventDefault(); show(agg.name); } },
      agg.name, el("span", { class: "via" }, via(agg.name).short));
    nav.append(link);
  }
  const section = (title, items, open) => {
    if (!items.length) return;
    nav.append(el("h4", {}, title));
    for (const item of items) {
      nav.append(el("a", { href: "#" + item.name, class: item.name === current ? "on" : "",
        onclick: (e) => { e.preventDefault(); open(item.name); } }, item.name));
    }
  };
  section(`Processes (${(model.processes || []).length})`, model.processes || [], showProcess);
  section(`Projections (${(model.projections || []).length})`, model.projections || [], showProjection);
  section(`Queries (${(model.queries || []).length})`, model.queries || [], showQuery);
  $("stream-agg").replaceChildren(...model.aggregates.map((a) => el("option", { value: a.name }, a.name)));
}

function show(name) {
  current = name;
  renderNav();
  const agg = model.aggregates.find((a) => a.name === name);
  const base = routes[name];
  const errors = Object.fromEntries(agg.errors.map((e) => [e.code, e]));
  const view = $("tab-model");
  put(view,
    el("h2", {}, agg.name, " ", el("small", {}, agg.persistence.replace("_", "-"))),
    el("p", { class: "doc" }, agg.doc || ""),
    el("p", {}, via(name).long),
    el("h3", {}, "Commands"),
    el("table", {}, el("thead", {}, el("tr", {}, el("th", {}, "command"), el("th", {}, "emits / errors"), el("th", {}, "scenarios"), el("th", {}, ""))),
      el("tbody", {}, agg.commands.map((c) => el("tr", {},
        el("td", {}, el("code", {}, c.name), c.route ? el("div", {}, el("code", {}, c.route)) : "", el("div", { class: "doc" }, c.doc)),
        el("td", {}, c.emits.map((e) => el("span", { class: "chip ev" }, e)),
          c.errors.map((code) => el("span", { class: "chip err", title: (errors[code] || {}).hint || "" }, code, errors[code] && errors[code].http ? " " + errors[code].http : ""))),
        el("td", {}, String(c.scenarios.length)),
        el("td", {}, base ? el("button", { class: "go", onclick: () => compose(agg, c.name) }, "Try") : ""))))),
    el("div", { id: "composer" }),
    el("h3", {}, "Events"),
    el("table", {}, el("tbody", {}, agg.events.map((e) => el("tr", {},
      el("td", {}, el("code", {}, e.name), e.version > 1 ? el("small", {}, " v" + e.version) : ""), el("td", { class: "doc" }, e.doc))))),
    el("h3", {}, "Errors"),
    el("table", {}, el("tbody", {}, agg.errors.map((e) => el("tr", {},
      el("td", {}, el("code", {}, e.code)), el("td", {}, String(e.http || 422)), el("td", { class: "doc" }, e.hint))))),
    agg.invariants.length ? el("h3", {}, "Invariants") : "",
    agg.invariants.length ? el("ul", {}, agg.invariants.map((i) => el("li", {}, el("code", {}, i.id), " ", i.doc))) : "",
    el("h3", {}, `Scenarios (${agg.scenarios.length})`),
    el("p", { class: "doc" }, "Given past events, when a command arrives, then these events or this error. ",
      "They run against decide with no server or database: ", el("code", {}, "cargo triad check"), "."),
    agg.scenarios.map((sc) => scenarioCard(sc.name, sc.source, [
      ["given", sc.given.length ? sc.given.map((g) => el("span", { class: "chip ev", title: pretty(g) }, variant(g))) : "a new stream"],
      ...sc.steps.flatMap((step) => [
        ["when", el("code", { title: pretty(step.when) }, step.command)],
        ["then", step.then.flatMap((t) => t.phrases).map((ph) => el("div", {}, ph))],
      ]),
    ])),
  );
}

// One scenario: given/when/then rows, and its code from the source file when the app runs
// from its workspace.
function scenarioCard(name, source, rows) {
  return el("div", { class: "scenario" }, el("h4", {}, name),
    el("dl", { class: "gwt" }, rows.map(([term, value]) => [el("dt", {}, term), el("dd", {}, value)])),
    source ? codeDetails(source) : "");
}

function codeDetails(source) {
  const body = el("div");
  const details = el("details", {}, el("summary", {}, "Code · ", el("code", {}, source)), body);
  details.addEventListener("toggle", async () => {
    if (!details.open || body.dataset.loaded) return;
    body.dataset.loaded = "1";
    const result = await getJson("/_triad/source?at=" + encodeURIComponent(source));
    if (!result.ok) {
      body.replaceChildren(el("p", { class: "doc" }, (result.body && result.body.detail) || "Source is not available."));
      return;
    }
    const pre = el("pre", { class: "code" });
    pre.innerHTML = result.body.html; // escaped and highlighted by the server
    body.replaceChildren(el("small", { class: "doc" }, `lines ${result.body.start}–${result.body.end}`), pre);
  });
  return details;
}

function showProcess(name) {
  current = name;
  renderNav();
  const process = model.processes.find((p) => p.name === name);
  put($("tab-model"),
    el("h2", {}, process.name, " ", el("small", {}, "process")),
    el("p", { class: "doc" }, process.doc),
    el("p", {}, "A process reacts to events in the log by sending commands. Each command it sends ",
      "carries the event that caused it, so the Trace tab can follow the chain. Its commands go ",
      "through decide like any other, and its actor is ", el("code", {}, "process:" + process.name), "."),
    el("h3", {}, `Scenarios (${process.scenarios.length})`),
    el("ul", {}, process.scenarios.map((sc) => el("li", {}, sc))));
}

function showProjection(name) {
  current = name;
  renderNav();
  const projection = model.projections.find((p) => p.name === name);
  const queries = (model.queries || []).filter((q) => q.projection === name);
  put($("tab-model"),
    el("h2", {}, projection.name, " ", el("small", {}, `projection v${projection.version} · ${projection.lifecycle} · ${projection.storage}`)),
    el("p", { class: "doc" }, projection.doc),
    el("p", {}, "The projection runner reads the log in order and folds these events into rows. ",
      "Its checkpoint is in the Projections tab; drop the rows and they are rebuilt from the log."),
    el("h3", {}, "Reads"),
    el("div", {}, projection.reads.map((r) => el("span", { class: "chip ev" }, r))),
    el("h3", {}, "Queries over it"),
    queries.length ? el("div", {}, queries.map((q) => el("span", { class: "chip q" }, q.name, q.live ? " · live" : ""))) : el("p", { class: "doc" }, "None."),
    projection.registered_at ? [el("h3", {}, "Registered"), codeDetails(projection.registered_at)] : "",
    el("h3", {}, `Scenarios (${projection.scenarios.length})`),
    projection.scenarios.map((sc) => scenarioCard(sc.name, sc.source, [
      ["given", sc.given.map((g) => el("span", { class: "chip ev", title: pretty(g) }, variant(g)))],
      ["then", (sc.rows || []).map((r) => el("div", {}, el("code", {}, r.key), r.row ? " has a row" : " has no row"))
        .concat(sc.expect_error ? [el("div", {}, "the fold fails")] : [])],
    ])));
}

function showQuery(name) {
  current = name;
  renderNav();
  const query = model.queries.find((q) => q.name === name);
  put($("tab-model"),
    el("h2", {}, query.name, " ", el("small", {}, "query")),
    el("p", { class: "doc" }, query.doc),
    el("p", {}, el("code", {}, "GET " + query.route), " reads ",
      el("a", { href: "#", onclick: (e) => { e.preventDefault(); showProjection(query.projection); } }, query.projection), ".",
      query.live ? " Live: an open page receives the row again over server-sent events whenever it changes." : ""),
    (query.params || []).length ? el("p", {}, "Parameters: ", query.params.map((p) => el("code", {}, p.name, " "))) : "",
    el("h3", {}, `Scenarios (${query.scenarios.length})`),
    query.scenarios.map((sc) => scenarioCard(sc.name, sc.source, [
      ["given", sc.given.length ? sc.given.map((g) => el("span", { class: "chip ev", title: pretty(g) }, variant(g))) : "no events"],
      ["when", el("code", {}, "GET " + Object.entries(sc.params || {}).reduce((path, [k, v]) => path.replace("{" + k + "}", v), query.route))],
      ["then", (sc.phrases || []).map((ph) => el("div", {}, ph))],
    ])));
}

async function compose(agg, name, preset) {
  const base = routes[agg.name];
  const picked = el("select", { "aria-label": "stream" });
  const typed = el("input", { placeholder: "or a new id", size: 18 });
  const known = await getJson("/_triad/x/ids?aggregate=" + encodeURIComponent(agg.name));
  const ids = known.ok && known.body && Array.isArray(known.body.ids) ? known.body.ids : [];
  picked.append(el("option", { value: "" }, ids.length ? "pick a stream" : "no streams yet"));
  for (const streamId of ids) picked.append(el("option", { value: streamId }, streamId));
  const wanted = preset || localStorage.getItem("triad.id." + agg.name) || "";
  if (ids.includes(wanted)) picked.value = wanted;
  else if (wanted) typed.value = wanted;
  picked.addEventListener("change", () => { if (picked.value) typed.value = ""; });
  const id = {};
  Object.defineProperty(id, "value", { get() { return picked.value || typed.value; } });
  const version = el("input", { placeholder: "x-expected-version (optional)", size: 26 });
  const key = el("input", { placeholder: "idempotency-key (optional)", size: 26 });
  const body = el("textarea", {}, pretty(commandBody(agg, name)));
  const out = el("div");
  const send = async () => {
    localStorage.setItem("triad.id." + agg.name, id.value);
    const headers = { "content-type": "application/json" };
    if (version.value) headers["x-expected-version"] = version.value;
    if (key.value) headers["idempotency-key"] = key.value;
    let url = `${base}/${encodeURIComponent(id.value)}/commands`;
    let payload = body.value;
    const command = agg.commands.find((item) => item.name === name);
    if (command && command.route && base) {
      const marker = command.route.indexOf("/{id}");
      const suffix = marker >= 0 ? command.route.slice(marker) : command.route;
      url = base + suffix.replaceAll("{id}", encodeURIComponent(id.value));
      try {
        const parsed = JSON.parse(body.value);
        if (parsed && typeof parsed === "object" && name in parsed) payload = JSON.stringify(parsed[name]);
      } catch (error) { /* keep the textarea text */ }
    }
    const result = await getJson(url, { method: "POST", headers, body: payload });
    out.replaceChildren(el("div", { class: "out" + (result.ok ? "" : " bad") },
      el("div", {}, `POST ${url} → ${result.status}`), el("pre", {}, pretty(result.body))));
  };
  $("composer").replaceChildren(el("h3", {}, "Send ", el("code", {}, name)),
    el("div", { class: "row" }, picked, typed, version, key), body,
    el("div", { class: "row" }, el("button", { class: "go", onclick: send }, "Send")), out);
}

async function loadStream() {
  const agg = $("stream-agg").value, id = $("stream-id").value;
  const result = await getJson(`/_triad/streams/${encodeURIComponent(agg)}/${encodeURIComponent(id)}`);
  const out = $("stream-out");
  if (!result.ok) return out.replaceChildren(el("pre", { class: "out bad" }, pretty(result.body)));
  const b = result.body;
  if (b.persistence === "state_stored") {
    return out.replaceChildren(el("p", {}, `version ${b.version}`), el("pre", { class: "out" }, pretty(b.state)));
  }
  out.replaceChildren(el("p", {}, `${b.events.length} events, version ${b.version}`),
    el("table", {}, el("thead", {}, el("tr", {}, ["v", "event", "payload", "meta"].map((h) => el("th", {}, h)))),
      el("tbody", {}, b.events.map((e) => el("tr", {}, el("td", {}, String(e.version)),
        el("td", {}, el("code", {}, e.event_type), e.schema_version > 1 ? el("small", {}, " v" + e.schema_version) : ""),
        el("td", {}, el("pre", {}, pretty(e.payload))), el("td", {}, el("pre", {}, pretty(compact(e.meta)))))))));
}

const compact = (meta) => Object.fromEntries(Object.entries(meta).filter(([, v]) => v != null));

function renderLag(body) {
  const lag = body.lag ?? 0;
  const waiting = body.waiting_at;
  if (waiting == null) {
    $("log-lag").textContent = `projection lag ${lag}`;
    return;
  }
  const seconds = Math.max(0, Math.round((body.waiting_ms || 0) / 1000));
  $("log-lag").textContent = `projection lag ${lag} · waiting at position ${waiting} for ${seconds}s`;
}

async function loadLog() {
  const after = Number($("log-after").value) || 0;
  const result = await getJson(`/_triad/log?after=${after}&limit=100`);
  if (!result.ok) return;
  renderLag(result.body);
  const rows = $("log-rows");
  for (const r of result.body.records) {
    rows.prepend(el("tr", {}, el("td", {}, String(r.position)),
      el("td", {}, el("a", { href: "#trace=" + r.position, title: "Trace this event" }, "trace")),
      el("td", {}, el("code", {}, `${r.aggregate}/${r.stream_id}`), el("small", {}, " v" + r.stream_version)),
      el("td", {}, el("code", {}, r.event_type)),
      el("td", {}, el("pre", {}, pretty(r.payload))), el("td", {}, el("pre", {}, pretty(compact(r.meta))))));
    $("log-after").value = r.position;
  }
}

function openTab(tab) {
  document.querySelector("main").classList.toggle("wide", tab !== "model");
  for (const b of document.querySelectorAll("nav button")) b.classList.toggle("on", b.dataset.tab === tab);
  for (const name of TABS()) $("tab-" + name).classList.toggle("hidden", name !== tab);
  if (tab === "log" && $("log-rows")) loadLog();
  if (tab === "trace") loadRecentTraces();
  if (tab === "components" && !$("components-frame").src) $("components-frame").src = "/_triad/components";
  if (tab === "tour" && !$("tour-frame").src) $("tour-frame").src = "/_triad/tour";
  if (tab === "queries" && $("query-list")) renderQueries();
  if (tab === "projections" && $("projection-list")) loadProjections();
}
for (const button of document.querySelectorAll("nav button")) {
  button.addEventListener("click", () => openTab(button.dataset.tab));
}

function renderQueries() {
  const list = $("query-list");
  const queries = model.queries || [];
  if (!queries.length) {
    list.replaceChildren(el("p", { class: "doc" }, "This model has no queries."));
    return;
  }
  list.replaceChildren(...queries.map((query) => {
    const inputs = (query.params || []).map((param) => el("input", { placeholder: param.name, "data-param": param.name, size: 16 }));
    const out = el("div");
    const run = async () => {
      let path = query.route;
      const extra = [];
      for (const input of inputs) {
        const token = "{" + input.dataset.param + "}";
        if (path.includes(token)) path = path.replace(token, encodeURIComponent(input.value));
        else if (input.value) extra.push(encodeURIComponent(input.dataset.param) + "=" + encodeURIComponent(input.value));
      }
      const url = extra.length ? path + "?" + extra.join("&") : path;
      const result = await getJson(url);
      out.replaceChildren(el("div", { class: "out" + (result.ok ? "" : " bad") },
        el("div", {}, `GET ${url} → ${result.status}`), el("pre", {}, pretty(result.body))));
    };
    return el("div", {}, el("h3", {}, query.name, " ", el("code", {}, query.route)),
      el("p", { class: "doc" }, query.doc || ("reads " + query.projection)),
      el("div", { class: "row" }, ...inputs, el("button", { class: "go", onclick: run }, "Run")), out);
  }));
}

async function loadProjections() {
  const result = await getJson("/_triad/projections");
  const list = $("projection-list");
  if (!result.ok) {
    list.replaceChildren(el("pre", { class: "out bad" }, pretty(result.body)));
    return;
  }
  if (!result.body.length) {
    list.replaceChildren(el("p", { class: "doc" }, "No projection has stored a checkpoint yet."));
    return;
  }
  list.replaceChildren(el("table", {},
    el("thead", {}, el("tr", {}, ["name", "version", "active", "position", "lag", "holder", "stale versions", "set aside"].map((h) => el("th", {}, h)))),
    el("tbody", {}, result.body.map((row) => el("tr", {},
      el("td", {}, el("code", {}, row.name)),
      el("td", {}, String(row.version)),
      el("td", {}, row.active ? "yes" : ""),
      el("td", {}, String(row.position)),
      el("td", {}, String(row.lag)),
      el("td", {}, row.holder || ""),
      el("td", {}, (row.stale_versions || []).join(", ")),
      el("td", {}, el("pre", {}, pretty(row.set_aside))))))));
}
const streamLoad = $("stream-load");
if (streamLoad) streamLoad.addEventListener("click", loadStream);
const logLoad = $("log-load");
if (logLoad) logLoad.addEventListener("click", loadLog);
setInterval(() => { const follow = $("log-follow"); if (follow && follow.checked) loadLog(); }, 1500);

// What each step of the flow is called in this app.
function here(id) {
  const aggs = model.aggregates || [];
  const queries = model.queries || [];
  const projections = model.projections || [];
  const processes = model.processes || [];
  const commands = aggs.flatMap((a) => a.commands.map((c) => a.name + "." + c.name));
  const scenarios = aggs.reduce((n, a) => n + a.scenarios.length, 0);
  const list = (items, max = 8) => items.length > max ? items.slice(0, max).join(", ") + ` and ${items.length - max} more` : items.join(", ");
  switch (id) {
    case "request": {
      const json = aggs.filter((a) => routes[a.name]).map((a) => `${a.name} at ${routes[a.name]}`);
      const html = aggs.filter((a) => !routes[a.name] && forms[a.name]).map((a) => `${a.name} at ${forms[a.name]}`);
      const none = aggs.filter((a) => !routes[a.name] && !forms[a.name]).map((a) => a.name);
      return [`${aggs.length} aggregates`, [
        json.length ? "JSON: " + list(json) : "",
        html.length ? "forms: " + list(html) : "",
        none.length ? "processes only: " + list(none) : "",
      ].filter(Boolean).join("; ")];
    }
    case "command": return [`${commands.length} commands`, list(commands)];
    case "decide": return [`${scenarios} scenarios test decide with no server`,
      "Open an aggregate in the Model tab to read them, with their code."];
    case "log": return [`${head} events stored`, "The Log tab shows them in order; each row links to its trace."];
    case "process": return [`${processes.length} processes`, list(processes.map((p) => p.name))];
    case "projection": return [`${projections.length} projections`, list(projections.map((p) => `${p.name} (${p.lifecycle})`))];
    case "read": return ["Their rows", list(projections.map((p) => `${p.name}: ${p.storage}`))];
    case "query": return [`${queries.length} queries`, list(queries.map((q) => q.name))];
    case "live": {
      const live = queries.filter((q) => q.live);
      return [`${live.length} live queries`, live.length ? list(live.map((q) => q.name)) : "None: pages read once."];
    }
    default: return ["", ""];
  }
}

function selectStage(id) {
  for (const item of document.querySelectorAll("#steps li")) item.classList.toggle("on", item.dataset.stage === id);
  for (const g of document.querySelectorAll("#flow .flow-stage")) {
    g.classList.toggle("flow-on", g.dataset.stage === id);
    g.classList.toggle("flow-dim", id !== null && g.dataset.stage !== id);
  }
  const item = document.querySelector(`#steps li[data-stage="${id}"]`);
  if (item) item.scrollIntoView({ block: "nearest", behavior: "smooth" });
}

async function renderGuide() {
  const [svg, flow] = await Promise.all([fetch("/_triad/flow.svg").then((r) => r.text()), getJson("/_triad/flow.json")]);
  stages = flow.ok ? flow.body : [];
  const box = $("flow");
  box.innerHTML = svg; // the server's own diagram, no script
  for (const g of box.querySelectorAll(".flow-stage")) {
    g.setAttribute("tabindex", "0");
    g.setAttribute("role", "button");
    g.setAttribute("aria-label", g.querySelector(".flow-title").textContent);
    g.addEventListener("click", () => selectStage(g.dataset.stage));
    g.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); selectStage(g.dataset.stage); } });
  }
  $("steps").replaceChildren(...stages.map((stage) => {
    const [count, names] = here(stage.id);
    return el("li", { "data-stage": stage.id, onclick: () => selectStage(stage.id) },
      el("h3", {}, stage.title, " ", el("small", { class: "doc" }, stage.caption)),
      el("div", {}, stage.explain),
      el("div", { class: "here" }, el("b", {}, "In this app: "), count, names ? ". " : "", names));
  }));
  $("guide-actions").replaceChildren(
    head ? el("button", { class: "go", onclick: () => { location.hash = "trace=" + head; } }, "Trace the newest event") : "",
    el("button", { class: "go", onclick: () => openTab("model") }, "Read the model"));
}

async function loadTrace(position) {
  $("trace-position").value = position;
  const out = $("trace-out");
  const result = await getJson("/_triad/trace/" + encodeURIComponent(position));
  if (!result.ok) return out.replaceChildren(el("pre", { class: "out bad" }, pretty(result.body)));
  const t = result.body;
  const people = t.events.filter((e) => !e.process).length;
  out.replaceChildren(
    el("p", {}, `${t.events.length} events from one cause at position ${t.root}`,
      t.complete ? "" : " (its own cause is further back than the trace looks)",
      t.truncated ? "; the list is cut short" : "", `. ${people} by a person or a request, the rest sent by processes.`),
    el("ol", { class: "tree" }, t.events.map((e) => el("li", {
        class: e.focus ? "focus" : "", style: `margin-left:${e.depth * 1.5}rem` },
      el("div", {}, el("small", {}, "#" + e.position, " "), el("code", {}, `${e.aggregate}/${e.stream_id}`), " ",
        el("span", { class: "chip ev", title: pretty(e.payload) }, e.event_type)),
      el("div", { class: "why" },
        e.process ? ["sent by process ", el("code", {}, e.process), " in reaction to the event above"] : ["by ", e.meta.actor || "an anonymous request"],
        e.commands.length ? [" · command ", e.commands.map((c) => el("code", {}, c, " "))] : ""),
      e.projections.length ? el("div", { class: "why" }, "updates ",
        e.projections.map((p) => el("span", { class: "chip" }, p.name)),
        e.queries.length ? [" → read by ", e.queries.map((q) => el("span", { class: "chip q" }, q.name, q.live ? " · live" : ""))] : "")
        : el("div", { class: "why" }, "no projection reads it")))));
}

async function loadRecentTraces() {
  const box = $("trace-recent");
  if (!box || box.childElementCount) return;
  const result = await getJson("/_triad/log?limit=20");
  if (!result.ok || !result.body.records) return;
  box.replaceChildren(...result.body.records.slice().reverse().map((record) =>
    el("a", { href: "#trace=" + record.position },
      "#" + record.position + " " + record.aggregate + "/" + record.stream_id + " " + record.event_type)));
}

function route() {
  const hash = decodeURIComponent(location.hash.slice(1));
  const trace = /^trace=(\d+)$/.exec(hash);
  if (trace) { openTab("trace"); loadTrace(trace[1]); return; }
  const tried = /^try=([^/]+)\/([^/]+)(?:\/(.*))?$/.exec(hash);
  if (tried && model) {
    openTab("model");
    const agg = model.aggregates.find((item) => item.name === tried[1]);
    if (agg) { show(agg.name); compose(agg, tried[2], tried[3] || ""); }
    return;
  }
  if (TABS().includes(hash)) openTab(hash);
}
window.addEventListener("hashchange", route);
$("trace-load").addEventListener("click", () => { location.hash = "trace=" + $("trace-position").value; });
$("trace-latest").addEventListener("click", async () => {
  const log = await getJson("/_triad/log?limit=1");
  if (log.ok && log.body.head) location.hash = "trace=" + log.body.head;
});

(async () => {
  let m = await getJson("/_triad/model");
  if (!m.ok) m = await getJson("/model");
  const [r, log, web] = await Promise.all([getJson("/_triad/routes"), getJson("/_triad/log?limit=1"), getJson("/_triad/web/features")]);
  if (web.ok && Array.isArray(web.body)) forms = Object.fromEntries(web.body.map((x) => [x.aggregate, x.base]));
  model = m.body;
  routes = Object.fromEntries(r.body.map((x) => [x.aggregate, x.base]));
  head = log.ok ? log.body.head : 0;
  $("title").textContent = `triad · ${model.app}`;
  document.title = `triad · ${model.app}`;
  if (model.aggregates.length) show(model.aggregates[0].name); else renderNav();
  await renderGuide();
  route();
})();

// The Tour tab appears when the app serves a guided tour of its own (debug builds).
fetch("/_triad/tour", { method: "HEAD" })
  .then((response) => { if (response.ok) $("tour-tab").hidden = false; })
  .catch(() => {});

// The Components tab appears when the app serves a triad-rs-web component gallery (debug builds).
fetch("/_triad/components", { method: "HEAD" })
  .then((response) => { if (response.ok) $("components-tab").hidden = false; })
  .catch(() => {});
