// Loads dashboard.js the way the browser does and opens #event/2.
// A crash in that view used to be caught by route() and shown as "This view failed",
// which cargo test never saw because nothing executed the script.
//
// The second view is a stream whose JSON says the log is waiting on a hole. The page
// must say so, rather than presenting the timeline as finished.
//
// The fake document is built in the same realm as the script: `el` checks `instanceof Node`.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const script = readFileSync(join(root, "src/dashboard.js"), "utf8");

const prelude = `
class Node {}
class El extends Node {
  constructor(tag) {
    super();
    this.tagName = String(tag).toUpperCase();
    this.children = [];
    this.attrs = {};
    this.className = "";
    this.style = {};
    this.hidden = false;
    this._text = "";
    this.parent = null;
    this.listeners = {};
  }
  set textContent(value) {
    this._text = value == null ? "" : String(value);
    this.children = [];
  }
  get textContent() {
    return this._text + this.children.map((child) => child.textContent ?? "").join("");
  }
  set id(value) { this.attrs.id = String(value); }
  get id() { return this.attrs.id || ""; }
  get dataset() { return { tab: this.attrs["data-tab"] }; }
  setAttribute(key, value) { this.attrs[key] = String(value); }
  getAttribute(key) { return this.attrs[key]; }
  removeAttribute(key) { delete this.attrs[key]; }
  addEventListener(type, fn) { (this.listeners[type] ||= []).push(fn); }
  append(...nodes) {
    for (const node of nodes.flat()) {
      if (node == null || node === false || node === "") continue;
      if (typeof node === "string" || typeof node === "number") {
        const text = new El("#text");
        text._text = String(node);
        text.parent = this;
        this.children.push(text);
      } else {
        node.parent = this;
        this.children.push(node);
      }
    }
  }
  replaceChildren(...nodes) {
    this.children = [];
    this._text = "";
    this.append(...nodes);
  }
  set innerHTML(html) {
    this.children = [];
    const match = /<([a-zA-Z0-9]+)/.exec(html);
    const child = new El(match ? match[1] : "span");
    child.parent = this;
    this.children.push(child);
  }
  get content() {
    return { firstChild: this.children[0] || null };
  }
}
function walk(node, visit) {
  visit(node);
  for (const child of node.children || []) walk(child, visit);
}
const body = new El("body");
for (const id of ["title", "find", "find-input", "view", "crumbs", "tour-tab", "components-tab"]) {
  const node = new El(id === "find" ? "form" : "div");
  node.id = id;
  body.append(node);
}
const document = {
  body,
  title: "",
  createElement: (tag) => new El(tag),
  getElementById(id) {
    let found = null;
    walk(body, (node) => { if (node.attrs && node.attrs.id === id) found = node; });
    return found;
  },
  querySelector: () => null,
  querySelectorAll: () => [],
};
const hashListeners = [];
const window = {
  scrollTo() {},
  addEventListener(type, fn) { if (type === "hashchange") hashListeners.push(fn); },
  dispatchEvent(event) { if (event.type === "hashchange") for (const fn of hashListeners) fn(event); },
};
const location = { hash: "#event/2", href: "http://127.0.0.1/_triad#event/2" };
const history = { replaceState() {} };
globalThis.Node = Node;
globalThis.document = document;
globalThis.window = window;
globalThis.location = location;
globalThis.history = history;
globalThis.__viewText = () => document.getElementById("view").textContent;
globalThis.__go = (hash) => { location.hash = hash; window.dispatchEvent({ type: "hashchange" }); };
`;

const trace = {
  events: [
    {
      focus: false, depth: 0, position: 1, event_id: "018f0000000070008000000000000001",
      event_type: "Opened", aggregate: "Account", stream_id: "a1", stream_version: 1,
      schema_version: 1, payload: { Opened: { owner: "ada" } }, recorded_at_ms: 1000,
      meta: { actor: null, tenant: null, correlation_id: "c1", causation_id: null },
      commands: ["Account.Open"], process: null, projections: [], queries: [],
    },
    {
      focus: true, depth: 1, position: 2, event_id: "018f0000000070008000000000000002",
      event_type: "Deposited", aggregate: "Account", stream_id: "a1", stream_version: 2,
      schema_version: 1, payload: { Deposited: { amount_cents: 500 } }, recorded_at_ms: 1005,
      meta: {
        actor: "process:welcome", tenant: null, correlation_id: "c1",
        causation_id: "018f0000000070008000000000000001",
      },
      commands: ["Account.Deposit"], process: "welcome",
      projections: [{ name: "AccountBalance" }], queries: [{ name: "Balance", live: true }],
    },
    {
      focus: false, depth: 2, position: 3, event_id: "018f0000000070008000000000000003",
      event_type: "Notified", aggregate: "Account", stream_id: "a1", stream_version: 3,
      schema_version: 1, payload: { Notified: { kind: "email" } }, recorded_at_ms: 1012,
      meta: {
        actor: "process:welcome", tenant: null, correlation_id: "c1",
        causation_id: "018f0000000070008000000000000002",
      },
      commands: ["Account.Notify"], process: "welcome", projections: [], queries: [],
    },
  ],
};

const streamBody = {
  aggregate: "Account", id: "a1", persistence: "event_sourced", version: 2,
  truncated: false, waiting_at: 9, waiting_ms: 2500,
  records: [
    {
      position: 1, event_id: trace.events[0].event_id, aggregate: "Account", stream_id: "a1",
      stream_version: 1, event_type: "Opened", schema_version: 1,
      payload: { Opened: { owner: "ada" } }, recorded_at_ms: 1000,
      meta: trace.events[0].meta,
    },
  ],
};

const model = {
  app: "Bank",
  aggregates: [{
    name: "Account", doc: "", persistence: "event_sourced", commands: [],
    events: [{ name: "Opened" }, { name: "Deposited" }], invariants: [], scenarios: [],
  }],
  projections: [], queries: [], processes: [],
};

const errors = [];
const context = vm.createContext({
  console: { error: (...args) => errors.push(args.map(String).join(" ")), log() {} },
  performance: { now: () => 0 },
  setTimeout, clearTimeout, setInterval, clearInterval,
  URLSearchParams, encodeURIComponent, navigator: {},
  JSON, Object, Array, Math, Date, Number, String, Promise, Error, parseInt, isNaN, RegExp,
  trace, streamBody, model,
});

const fetchSource = `
globalThis.fetch = (url, options = {}) => {
  const path = String(url).split("?")[0];
  const respond = (body, ok = true, status = 200) => Promise.resolve({
    ok, status, text: async () => JSON.stringify(body),
  });
  if (options.method === "HEAD") return Promise.resolve({ ok: false, status: 404 });
  if (path === "/_triad/model" || path === "/model") return respond(model);
  if (path === "/_triad/routes") return respond([]);
  if (path === "/_triad/web/features") return respond([]);
  if (path === "/_triad/log") return respond({ records: [], head: 3, position: 3, lag: 0, waiting_at: null, waiting_ms: null });
  if (path === "/_triad/trace/2") return respond(trace);
  if (path === "/_triad/streams/Account/a1") return respond(streamBody);
  return respond({ title: "not stubbed", detail: String(url) }, false, 404);
};
`;

vm.runInContext(prelude + fetchSource + script, context);

async function settle() {
  for (let i = 0; i < 40; i++) await new Promise((resolve) => setImmediate(resolve));
}

function fail(message) {
  throw new Error(`${message}\n${errors.join("\n")}`);
}

await settle();
const eventText = vm.runInContext("__viewText()", context);
if (eventText.includes("This view failed")) fail(`event view crashed: ${eventText}`);
if (!eventText.includes("Deposited")) fail(`event type missing: ${eventText}`);
if (!eventText.includes("+7 ms")) fail(`effect time was not rendered (the old at() crash): ${eventText}`);
if (!eventText.includes("AccountBalance")) fail(`projection link missing: ${eventText}`);
if (errors.length) fail(errors.join("\n"));

vm.runInContext("__go('#stream/Account/a1')", context);
await settle();
const streamText = vm.runInContext("__viewText()", context);
if (streamText.includes("This view failed")) fail(`stream view crashed: ${streamText}`);
if (!streamText.includes("waiting at position 9")) fail(`open hole was not shown: ${streamText}`);
if (!streamText.includes("for 2.5s")) fail(`wait duration missing: ${streamText}`);
if (errors.length) fail(errors.join("\n"));
console.log("event view rendered; stream view names the open hole");
