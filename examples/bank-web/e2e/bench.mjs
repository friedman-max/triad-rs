// Measures bank-web in a real browser: command round trips and live fan-out to N tabs.
// run.sh starts the server; bench.sh runs this with the state cache on and off.
//
//   examples/bank-web/e2e/run.sh bench.mjs [rounds] [tabs,tabs,...]
//
// Round trip, from the moment the browser sends the POST: the POST alone; until the tab's
// account view (the aggregate) shows the change over SSE; until its projected balance does (the
// command, the projection runner, the live query and SSE).
// Fan-out: N tabs on one account; one deposit; the time until the last tab shows it.
// Times are wall-clock ms, browser and server on the same host.
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const BASE = process.env.BANK_WEB_URL || 'http://127.0.0.1:3000';
const rounds = Number(process.argv[2] ?? 30);
const fanouts = (process.argv[3] ?? '1,10,25,50').split(',').map(Number);
const BALANCE = '[data-query=Balance] .amount';
const DEPOSIT = "form[data-triad-command='Account.Deposit']";

const pct = (xs, p) => {
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))];
};
const fmt = (xs) => `p50 ${pct(xs, 50).toFixed(1)} ms, p95 ${pct(xs, 95).toFixed(1)} ms`;
const dollars = (cents) => `$${(cents / 100).toFixed(2)}`;

const VIEW = 'p.muted';

// Watches the page; records Date.now() when `sel` first shows `text` (balance by default).
const arm = (page, text, sel = BALANCE) =>
  page.evaluate(
    ([sel, text]) => {
      window.__observer?.disconnect();
      window.__seen = undefined;
      const done = () => {
        const el = document.querySelector(sel);
        if (window.__seen === undefined && el && el.textContent.trim() === text) {
          window.__seen = Date.now();
        }
      };
      window.__observer = new MutationObserver(done);
      window.__observer.observe(document.body, {
        subtree: true,
        childList: true,
        characterData: true,
      });
      done();
    },
    [sel, text],
  );
const seen = async (page) => {
  await page.waitForFunction(() => window.__seen !== undefined, null, { timeout: 15000 });
  return page.evaluate(() => window.__seen);
};

const browser = await chromium.launch();
const contexts = [];
const tab = async (path) => {
  const context = await browser.newContext();
  contexts.push(context);
  const page = await context.newPage();
  await page.goto(`${BASE}${path}`);
  return page;
};
const ready = (page) => page.locator(`${DEPOSIT} button:not([disabled])`).waitFor();
// Returns when the browser started the POST (epoch ms) and the POST's own duration.
const deposit = async (page, cents) => {
  const form = page.locator(DEPOSIT);
  await form.locator('input[name=amount_cents]').fill(String(cents));
  const response = page.waitForResponse((r) => r.request().method() === 'POST');
  await form.locator('button').click();
  await (await response).finished();
  const timing = (await response).request().timing();
  return { t0: timing.startTime, post: timing.responseEnd };
};
const openAccount = async (page) => {
  await page.fill('input[name=owner]', 'bench');
  await page.click('text=Open account');
  await page.locator(BALANCE, { hasText: '$0.00' }).first().waitFor({ timeout: 10000 });
};

try {
  const results = [];
  {
    const page = await tab(`/accounts/bench-rt-${Date.now()}`);
    await openAccount(page);
    const visible = [];
    const views = [];
    const posts = [];
    for (let i = 1; i <= rounds; i++) {
      // Two deposits a round. The view says "version N" (the open is version 1); the balance
      // grows a cent a deposit.
      await ready(page);
      await arm(page, `Overdraft limit $0.00 · version ${2 * i}`, VIEW);
      let { t0, post } = await deposit(page, 1);
      views.push((await seen(page)) - t0);
      posts.push(post);
      await ready(page);
      await arm(page, dollars(2 * i));
      ({ t0 } = await deposit(page, 1));
      visible.push((await seen(page)) - t0);
    }
    results.push(`POST /accounts/{id}/Deposit, request to response (${rounds}): ${fmt(posts)}`);
    results.push(`POST to the account view updated over SSE (${rounds}): ${fmt(views)}`);
    results.push(`POST to the projected balance updated over SSE (${rounds}): ${fmt(visible)}`);
  }
  for (const n of fanouts) {
    const path = `/accounts/bench-fan${n}-${Date.now()}`;
    const pages = [];
    for (let i = 0; i < n; i++) pages.push(await tab(path));
    await openAccount(pages[0]);
    for (const p of pages) {
      await p.locator(BALANCE, { hasText: '$0.00' }).first().waitFor({ timeout: 15000 });
    }
    const last = [];
    const first = [];
    const fanRounds = Math.max(5, Math.min(rounds, 10));
    for (let i = 1; i <= fanRounds; i++) {
      await ready(pages[0]);
      await Promise.all(pages.map((p) => arm(p, dollars(i))));
      const { t0 } = await deposit(pages[0], 1);
      const times = await Promise.all(pages.map(seen));
      last.push(Math.max(...times) - t0);
      first.push(Math.min(...times) - t0);
    }
    results.push(`fan-out to ${n} tab${n === 1 ? '' : 's'} (${fanRounds}): first tab ${fmt(first)}; last tab ${fmt(last)}`);
    for (const c of contexts.splice(0)) await c.close();
  }
  const cache = process.env.TRIAD_STATE_CACHE ?? '10000 (default)';
  const store = process.env.DATABASE_URL ? 'Postgres' : 'memory';
  console.log(`bank-web bench: ${BASE}, store ${store}, state cache ${cache}`);
  for (const line of results) console.log(`  ${line}`);
} finally {
  await browser.close();
}
