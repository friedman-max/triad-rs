# Pawtrace plan: Maud + Datastar on triad-rs

Pawtrace is the triad-rs demo: a pet shop, its back office (CRM, ERP, analytics) and an
inspector. It is built on `triad-rs-web` ([ADR 0001](../../docs/adr/0001-web-adapter-axum-maud-datastar.md)):
pages are rendered on the server, and the browser runs Datastar and nothing else.

**Status: built (2026-12-05).** The sections from "Crate layout" on are the plan as it was
approved. Where the build went another way, [As built](#as-built) below says so, and that
section wins. How to run it: [pawtrace-web/README.md](pawtrace-web/README.md).

Build order: **1 gallery → 2 tokens and base components → 3 shop → 4 admin**.

## As built

| Planned | Built |
|---|---|
| `Policy` + `drive_policy` + a saga aggregate | ADR 0005 merged first, so the domain uses its blocks. `aggregate::<A>()`, `query::<R>()` with `.optional_param` and `.live`, and three `Process` blocks (`checkout`, `stock`, `restock`) whose `react` returns command intents. `pawtrace-web/src/driver.rs` runs them with idempotency keys `{process}:{event_id}:{index}` |
| 13 aggregates | 8: `Product` (stock lives on it), `Cart`, `Order`, `Payment`, `Customer`, `FollowUp`, `Supplier`, `PurchaseOrder`. `Shipment` became an `Order` state with a carrier. `SupportCase` and the ticket queue were left out, and so were the general ledger and `/admin/finance` |
| `src/features/`, `src/layout.rs` | `src/shop/` and `src/admin/` (pages and the features their forms post to), `src/shell.rs` (both shells), `src/read.rs` (typed query reads) |
| Order replay at version *n* | Not built. The order page shows its steps and the events behind them. The dev dashboard at `/_triad` already shows every stream |
| Admin traffic toggle | Not built. Live queries are fed by real commands: place an order in the shop and the admin KPIs, funnel and tables follow |
| Admin overview activity feed | The overview has the live KPIs and a revenue chart, then panels that load as they scroll in: orders by status, the reorder queue, follow-ups and the latest orders |
| `modal` for PO actions | PO actions are plain buttons by status. The `modal` component is in the gallery but no page uses it |
| `donut` | A `share_bar` (one stacked bar plus a legend and a table) replaces it: easier to read and to label |
| Store | `MemoryStore` by default; `PostgresStore` when `DATABASE_URL` is set. The seed runs only into an empty log (`seed::seed_if_empty`), so a database is seeded once. [`docker/`](docker) runs Postgres and the app with Compose |
| Read after write | On Postgres the projection runner commits a moment after the command. A page that is opened straight after its write either waits for the row (`read::query_fresh`, used by the purchase order page) or is live (`ProductMovements` on the product page, which a received delivery reaches in two hops) |
| `tick-a`/`tick-b` not needed | Needed after all. Datastar morphs a patch into the page and keeps the nodes, so an animation runs again only when its class changes. The cart count (`bump-a`/`bump-b`) and the stock number (`tick-a`/`tick-b`) alternate by parity |
| Motion | The design's keyframes are ported to `app.css`, all inside `prefers-reduced-motion: no-preference`: the hero's line reveal, rising lede and drifting tiles, nav underline sweep, card lift, scroll-in cards (`animation-timeline: view()` where supported), staggered product, checkout, order and admin panels, the order check drawing in, bars growing and lines drawing. The card lift uses `translate` so it does not fight the scroll-in `transform` |

Components in the gallery (37, in 32 files): `button`, `link`, `breadcrumb`, `input` (with a
multiline textarea), `select`, `checkbox`, `form_field`, `card`, `badge`, `alert`, `modal`,
`tabs`, `dropdown_menu`, `data_table`, `pagination`, `empty_state`, `stat_tile`, `page_header`,
`icon`, `icon_sheet`, `theme_toggle`, `drawer`, `timeline`, `sparkline`, `line_chart`,
`bar_chart`, `share_bar`, and the composites `hero`, `shop_header`, `shop_footer`, `admin_shell`,
`category_tile`, `product_card`, `stock_card`, `cart_line`, `order_steps`, `order_totals`.

Framework gaps that were fixed in `triad-rs-web` along the way: gzip for pages, `WebApp::asset`,
`QueryDecl::optional_param`, named views (`Feature::view`, `CommandForm::view` / `instance`,
`live_view`, `view_frame`), and documented unit enums as `<select>` fields
([web.md](../../docs/web.md#more-than-one-view-of-an-aggregate)).

## Crate layout

The demo joins the root workspace, so `scripts/check.sh` covers it. The `exclude` line goes.

```text
demo/pawtrace/
  pawtrace/            pure domain: aggregates, projections, queries, specs (no IO)
  pawtrace-triad/      model binary: cargo triad -p pawtrace-triad describe|check|query
  pawtrace-web/        role = "adapter": the web app, built like examples/bank-web
    assets/            tokens.css, app.css, fonts/*.woff2
    src/components/    gallery components, one file each (Rust fn -> Markup + examples)
    src/features/      one folder per aggregate or page group: mod.rs + views.rs
    src/layout.rs      shop shell, admin shell
    src/seed.rs        seed data, sent as commands
    e2e/               Playwright: smoke, interactions, axe, page weight
```

## 1. The component gallery (in `triad-rs-web`, dev only)

### The registration API: a builder

A component is a plain function from a typed props struct to `Markup`. Its examples sit next to
it, built the same way as `Feature::new(..).example(..)`:

```rust
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ButtonProps {
    pub label: String,
    pub variant: ButtonVariant, // Primary | Secondary | Danger | Ghost
    pub size: Size,             // Sm | Md | Lg
    pub state: ButtonState,     // Idle | Disabled | Loading
}

pub fn button(p: &ButtonProps) -> Markup { html! { /* … */ } }

pub fn component() -> Component<ButtonProps> {
    Component::new("button", button)
        .group("Base")
        .notes("One action per form. Loading keeps the width and sets aria-busy.")
        .example("primary", ButtonProps { label: "Add to cart".into(), ..Default::default() })
        .example("secondary", ButtonProps { variant: ButtonVariant::Secondary, ..Default::default() })
        .example("danger", ButtonProps { variant: ButtonVariant::Danger, ..Default::default() })
        .example("disabled", ButtonProps { state: ButtonState::Disabled, ..Default::default() })
        .example("loading", ButtonProps { state: ButtonState::Loading, ..Default::default() })
}

// components/mod.rs: an explicit list, like features
pub fn gallery() -> Gallery {
    Gallery::new().add(button::component()).add(card::component()) // …
}

// lib.rs
WebApp::new(runtime).gallery(components::gallery())
```

**Why a builder:**

| Option | Verdict |
|---|---|
| **Builder** (`Component::new(name, fn).example(..)`) | **Chosen.** Same shape as `Feature` and the ADR 0005 blocks. Examples sit beside the function. rustfmt and rust-analyzer work on it. No new types per component |
| Trait (`impl Component for Button`) | A marker type per component and more lines, for nothing gained |
| Attribute proc macro | ADR 0005 already rejects these: rustfmt doesn't format them, completion breaks, and examples don't fit in an attribute |
| Auto-registration (`inventory`, `linkme`) | Implicit and linker-dependent. An explicit list is greppable, and `cargo triad add component` edits it |

**Why `JsonSchema` on props:** triad already derives it for commands, and `decode_command`
already turns form fields into typed values with a schema. The gallery reuses that path. The
props panel's controls come from the schema:

| Schema type | Control |
|---|---|
| enum | select |
| bool | checkbox |
| string | text input |
| number | number input |
| nested struct | fieldset |
| list | read-only |

Components only ever see the typed struct. No string maps get passed around.

### What the gallery serves (debug builds only)

| Route | What |
|---|---|
| `/_triad/components` | Index grouped by `group`, with search |
| `/_triad/components/{name}` | Every example, each in its own `<iframe>`. Also the props panel, the theme toggle (light/dark), viewport buttons (mobile 390 / tablet 768 / desktop 1280), a Rust usage snippet and the notes |
| `/_triad/components/{name}/frame?example=…&theme=…&<props>` | One rendering on an isolated page, with the app's stylesheet |

- **Props panel:** `data-bind` signals. The playground iframe's `src` is a `data-attr:src`
  expression built from those signals, so every change makes the server render the component
  again. An iframe gives real media queries at each viewport width, and CSS can't leak between
  examples.
- **Usage snippet:** generated from the example's `Debug` output (`button(&ButtonProps { … })`).
  `.usage("…")` overrides it.
- **Live reload:** the existing debug `reload.js` plus `cargo triad dev`, which restarts the app
  on save.
- **Dashboard tab:** `triad-http`'s `/_triad` page gets a **Components** tab, an iframe of
  `/_triad/components`. It appears only when that URL answers 200; `triad-http` doesn't depend
  on `triad-web`.
- **Compiled out of release builds:** the routes module is `#[cfg(debug_assertions)]`, and
  `WebApp::gallery` does nothing in release. The example functions then have no callers and are
  dropped.

### Tests from the same declarations

- **Snapshots:** `insta` snapshots every example of every component, from
  `gallery().examples()`, as HTML pretty-printed for readable diffs.
- **Accessibility:** a Playwright run opens every gallery page and frame and runs `axe-core`
  (WCAG 2.1 AA). Any violation fails the run. axe is a dev dependency of `e2e/` only.
- **Page weight:** a Rust test gzips each frame's HTML plus the app CSS and checks the budget
  below. Each page test does the same for its page.
- **`cargo triad add component <name>`** writes `src/components/<name>.rs`: a props struct, a
  variant enum, the function, `component()` with two examples and a snapshot test. It also adds
  the component to `gallery()`, the way `add aggregate` registers in `lib.rs`.

## 2. Design tokens

One static file, `tokens.css`, served through `WebApp::stylesheet` (content-hashed URL, cached
for a year). There's no Tailwind and no CSS-in-JS. Values come from the six design files.

| Group | Tokens |
|---|---|
| **Colour, store (light)** | `--bg #F5F6F8` `--surface #FFF` `--ink #14161A` `--ink-2 #4A505C` `--ink-3 #5B6170` `--line #E3E5EA` `--line-strong #D5D8DE` `--line-soft #EEF0F3` `--accent #C2410C` `--accent-strong #9A3412` `--accent-soft #FDE7DA` `--ok #23683F` `--warn #8A5A00` `--bad #B42318`, plus soft fills per tone |
| **Colour, admin (`data-brand=admin`)** | the same names: `--bg #F4F5F7` `--ink #101828` `--ink-2 #344054` `--ink-3 #475467` `--muted #667085` `--line #DCDFE4` `--line-soft #EAECF0` `--accent #175CD3` `--accent-strong #1849A9` `--ok #067647` `--warn #B54708` |
| **Colour, dark (`data-theme=dark`)** | from the inspector: `--bg #0E1013` `--surface #161A20` `--line #262C35` `--line-strong #3A424E` `--ink #E6E8EB` `--muted #9AA3AF` `--accent #FB923C` `--link #FDBA74` `--ok #4ADE80` `--info #60A5FA` `--warn #FBBF24` `--bad #F87171` |
| **Chart series** | violet `#C4B5FD`, pink `#F9A8D4`, plus the tones above, in a fixed order |
| **Fonts** | `--font-sans` Inter, `--font-display` Space Grotesk, `--font-mono` JetBrains Mono. Admin: IBM Plex Sans and Plex Mono. All self-hosted latin woff2 (OFL licensed), `font-display: swap` |
| **Type scale** | `--text-11 12 13 14 15 17 20 24 30 38 44 68`. The design's odd sizes (10, 16, 18, 19, 22, 23, 26, 28, 40, 48) snap to the nearest step |
| **Spacing** | `--space-2 4 6 8 10 12 14 16 18 20 24 28 32 48 56`, named in px. The design works on a 2px grid |
| **Radii** | `--radius-4 6 8 10 12 14 18 24` and `--radius-pill 999px` |
| **Shadows** | `--shadow-card 0 12px 20px -12px rgba(20,22,26,.4)`, `--shadow-lift 0 22px 40px -22px …`, `--shadow-accent 0 10px 24px -10px rgba(194,65,12,.6)`, `--shadow-toast 0 16px 32px -12px rgba(16,24,40,.25)`, `--shadow-drawer 0 -16px 40px -20px rgba(0,0,0,.5)`, `--ring` (store `0 0 0 4px rgba(194,65,12,.14)`, admin `0 0 0 3px rgba(23,92,211,.15)`) |
| **Motion** | `--ease-out cubic-bezier(.16,1,.3,1)` `--ease-in-out cubic-bezier(.645,.045,.355,1)` `--dur-fast 150ms` `--dur 250ms` `--dur-slow 700ms`. Every animation has a `prefers-reduced-motion` fallback |
| **Focus** | `:focus-visible` uses a 2px outline in `--accent` with a 3px offset, in every theme |

## 3. Component map

Base components first, then app composites built only from them. Every component goes in the
gallery with examples, snapshots and an axe pass before any page uses it.

| Design / Leptos piece | Gallery component | Examples |
|---|---|---|
| `.btn` variants, Add to cart, Draft PO | `button` | primary, secondary, danger, ghost, disabled, loading, sizes |
| `.nav-a`, panel links, breadcrumbs | `link` | inline, nav (current), breadcrumb |
| checkout inputs, admin search | `input` | text, email, number, search, error, disabled |
| size pills, delivery radio cards, period select | `select` | native, segmented (radio pills), radio cards |
| (no design) | `checkbox` | on, off, disabled |
| label + input + error slot | `form_field` | plain, hint, error, required |
| product card, panels, admin `.panel` | `card` | plain, with header, interactive (lift) |
| stock pills, status pills, nav badges | `badge` | ok, warn, bad, info, neutral, count |
| add-to-cart toast, admin toast, demo-mode notice | `alert` / `toast` | info, success, warning, error, dismissible |
| (no design) | `modal` | confirm, form. Native `<dialog>` |
| admin tabs, order replay steps | `tabs` | links (route tabs), panels |
| admin avatar menu | `dropdown_menu` | Native `<details>` with keyboard support |
| reorder, journal, activity, customers, event log | `data_table` | plain, sortable, filterable, paginated, live row |
| (data tables) | `pagination` | first, middle, last page |
| (no design: empty cart, no orders) | `empty_state` | with action, without |
| KPI tiles, stock card, inspector KPIs | `stat_tile` | value, delta up/down, live |
| store nav, admin side nav | `nav` / `sidebar` | store, admin with badges, collapsed (mobile) |
| title bar + breadcrumb + actions | `page_header` | store, admin |
| revenue bars | `bar_chart` (SVG) | plain, with today, hover tooltips (CSS) |
| funnel, latency bars | `bar_chart` horizontal | |
| (new) | `sparkline`, `line_chart`, `donut` (SVG) | |
| inspector drawer | `drawer` | closed, open. Native `<details>`, sticky, opens upward |
| paw logo, icons | `icon` | every icon, inline SVG |
| **Composites:** category tile, product card, stock card, cart line, delivery option, saga step, compensation chips, order progress, event timeline, live activity row, reorder row, PO row, customer row, ticket, context filter, read-model row | one gallery component each, group "Shop" or "Admin" | |

## 4. Pages, components, commands and queries

The ids, cart and customer, come from a cookie minted at the edge, and `Feature::authorize`
turns it into a `Ctx`. Admin uses the same hook with a demo admin session. There's no identity
system.

### Shop

| Page | Components | Commands (POST) | Queries (live: L) |
|---|---|---|---|
| `/` home | nav, card, category tile, product card, badge, button | none (search is a GET) | `CatalogView`, `BestSellersView` (L, for stock badges) |
| `/products/{sku}` | breadcrumb, image thumbs (radio group), select (segmented), input (qty), button, stock card, toast, drawer, data_table | `Cart.AddItem` | `ProductDetailView` (by_key), `InventoryLevels` (L, by_key), `StockMovements` (L) |
| `/cart` *(no design)* | data_table, input, button, empty_state | `Cart.ChangeQuantity`, `Cart.RemoveItem` | `CartView` (L, by_key) |
| `/checkout` | form_field, input, select (radio cards), card, alert, button, drawer, saga step | `Checkout.Place`: one form, sent with an idempotency key | `CartView`, `CheckoutView` (L, saga progress) |
| `/orders/{id}` | page_header, order progress, card, data_table, drawer + event timeline | none | `OrderSummaryView` (L, by_key). Replay at version *n* via `@get` |
| `/orders` *(no design)* | data_table, pagination, empty_state | none | `OrderHistory` (by customer) |

### Admin

| Page | Components | Commands | Queries |
|---|---|---|---|
| `/admin` overview | sidebar, page_header, stat_tile, bar_chart, data_table, live activity row. Panels below the fold load with `@get` | none | `KpiView` (L), `RevenueByDay`, `ActivityFeed` (L) |
| `/admin/finance` | card, data_table, stat_tile | none | `GeneralLedgerView`, `RevenueByDay` |
| `/admin/inventory` | data_table (sort/filter/page), badge, button | `PurchaseOrder.Draft` | `InventoryLevels` (L), `ReorderQueue` |
| `/admin/purchase-orders[/{id}]` *(list designed, detail not)* | data_table, badge, button, modal | `PurchaseOrder.Approve`, `.Send`, `.Receive` | `PurchaseOrderView` |
| `/admin/suppliers[/{id}]` *(no design)* | data_table, form_field, button | `Supplier.Register`, `Supplier.Update` | `SupplierView` |
| `/admin/customers` | stat_tile (segments), data_table, ticket | none | `Customer360View`, `TicketQueueView` (L) |
| `/admin/customers/{id}` *(no design)* | page_header, card, form_field, data_table | `Customer.AddNote`, `FollowUp.Schedule`, `FollowUp.Complete`, `SupportCase.Close` | `Customer360View` (by_key), `FollowUpQueue` (L) |
| `/admin/analytics` | bar_chart, donut, line_chart, sparkline, data_table | none | `FunnelView`, `BestSellersView`, `SalesByCategory`, `StockOverTime` |

## 5. New domain work

This section is the plan as it was approved. The blocks have landed, and Pawtrace uses them.
[As built](#as-built) is what shipped. The lists below are that proposal, not the current crates.

| Kind | New |
|---|---|
| **Aggregates** | `Product`, `StockItem` (on hand, reserved, per warehouse), `Cart`, `Order`, `Payment`, `Shipment`, `Customer` (profile, pets, notes), `FollowUp`, `SupportCase`, `Supplier`, `PurchaseOrder`, `CheckoutSaga` (a process-manager aggregate, as in `examples/dunning`) |
| **Projections** | the 12 named: `CatalogView`, `ProductDetailView`, `InventoryLevels`, `BestSellersView`, `OrderSummaryView`, `RevenueByDay`, `GeneralLedgerView`, `PurchaseOrderView`, `Customer360View`, `TicketQueueView`, `FunnelView`, `KpiView`. Plus `CartView`, `CheckoutView`, `OrderHistory`, `StockMovements`, `ActivityFeed`, `ReorderQueue`, `SupplierView`, `FollowUpQueue`, `SalesByCategory`, `StockOverTime` |
| **Processes** (`Policy` + `drive_policy`) | checkout: place → commit stock → authorize payment → confirm → create shipment, with compensation on a declined card (release stock → cancel order → restore cart). Reserve stock on `ItemAddedToCart`, and remove the item if that fails. Release reservations when a cart is abandoned (30-minute timer). Receiving a PO adds stock. A due follow-up becomes overdue (timer) |
| **Seed** | a binary sends commands through `Runtime::execute`, with fixed ids and clock values |

The payment provider is a port with a fake adapter. Card `4242 4242 4242 4242` succeeds and
`4000 0000 0000 0002` is declined; the design's "Simulate a declined card" button uses the second.

## Decisions (2026-12-05)

| Question | Decision |
|---|---|
| Framework gaps 1–5 below | Fix them in triad-rs as part of this work |
| Funnel | Starts at "Added to cart": *Added to cart → Checkout started → Order placed → Paid → Shipped*. A `ProductViewed` event would turn every page view (a GET) into a write, fill the business log with traffic noise and slow every replay. Page analytics belong outside the event store |
| Inspector page | Dropped. `/_triad` is the inspector; page drawers link to it |
| Dark mode | Light and dark for both store and admin |
| Saga slow motion | Not built. The drawer lists each step with its real duration |
| KPI count-up | Dropped for a CSS fade-in |

## 6. Gaps in triad-rs

| # | Gap | Proposal |
|---|---|---|
| 1 | Pages are not gzipped. `WebApp` compresses SSE and assets, not HTML responses | Add gzip for `text/html` in `triad-web` (small) |
| 2 | No way to serve fonts or other binary files | `WebApp::asset(path, bytes, content_type)` with an immutable cache |
| 3 | Query params are all required, so a table's sort, filter and page can't be optional | `QueryDecl::optional_param`, or always send defaults (no framework change) |
| 4 | A query without `by_key` loads every row of its projection | Fine at demo size. Note it in docs/status.md |
| 5 | No load-at-version, which order replay needs | `Runtime::load_at(id, version)`: ADR 0003 lists it as "small, later". Otherwise fold `load_events` in the web crate |
| 6 | ADR 0005 process blocks (landed) | Pawtrace uses `Process` blocks; see [As built](#as-built). `Policy` + `drive_policy` remains for code that has not moved |
| 7 | `page()` has no head hook (font preloads, `data-theme` on `<html>`) | Put the theme on a wrapper element; add `page_with` only if preloads measurably help |
| 8 | Funnel steps "Sessions" and "Viewed product" aren't domain events | Either record `ProductViewed` (a write per page view), or start the funnel at "Added to cart" |

## 7. Design features with no direct equivalent

| Design (JS) | Here |
|---|---|
| Simulated feeds (`setInterval`) | Real live queries over SSE, fed by real commands. A demo "traffic" toggle on the admin runs a background task that sends commands |
| KPI count-up (requestAnimationFrame) | Dropped: the server sends final numbers, which fade in with CSS. A CSS `@property` counter can't print `$412,880` |
| `tick-a`/`tick-b` restart trick | Kept: Datastar morphs patches and keeps the node, so the class alternates by parity (see [As built](#as-built)) |
| Chart hover tooltip | CSS `:hover` / `:focus-within` on SVG bars, so it works from the keyboard |
| Inspector drawer | Native `<details>`: keyboard and screen reader support for free |
| Toast auto-hide | CSS animation, plus a dismiss button that sets a signal |
| Saga stepping at 720 ms | Real steps, each with its measured duration and the events it wrote |
| The Console inspector page | Dropped for `/_triad` |
| Dark mode for store and admin | Not in the design. Derived from the inspector palette |

## 8. Performance budget and how it's checked

| Rule | Check |
|---|---|
| < 50 KB HTML + CSS gzipped per page | A Rust test per page and per gallery frame, plus a Playwright step reporting transferred bytes |
| No WASM; Datastar is the only JS | A test checks that every page's `<script>` tags are Datastar (and `reload.js` in debug) |
| First paint never waits on a client fetch | Every page renders complete on the server. Live queries render the current answer in the HTML first, then subscribe |
| Admin panels below the fold load with `@get` | `data-on-intersect="@get(…)"` with a rendered skeleton |

## 9. Tests

- Domain: given/when/then scenarios for every aggregate, projection and query, and
  `cargo triad -p pawtrace-triad check --strict`.
- Web: one test per page like `examples/bank-web/tests/web.rs`: renders, forms post commands,
  rejections re-render with errors, `assert_forms()`.
- Gallery: insta snapshots, axe, page weight.
- Playwright: smoke over every page, interactions (add to cart, checkout happy and declined,
  replay, Draft PO, table sort/filter/page, live updates in two windows), and axe on pages.
- Done means `scripts/check.sh` (with `TRIAD_TEST_DATABASE_URL`, local Postgres 16) and
  `scripts/check-docs.sh` both pass.
