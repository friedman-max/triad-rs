// Shared by the bank-web browser tests: the server's address, a headless Chromium, and a
// context that records a video and a Playwright trace into $BANK_WEB_ARTIFACTS.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { chromium } = require('playwright');

const BASE = process.env.BANK_WEB_URL || 'http://127.0.0.1:3000';
const ARTIFACTS = process.env.BANK_WEB_ARTIFACTS || path.join(os.tmpdir(), 'bank-web-artifacts');

/**
 * Runs `body(open)` with a fresh browser. `open(path)` returns a page in its own context (its
 * own cookies, like a second window), with console errors collected in `page.errors`;
 * `setup(page)`, when given, runs before the page loads (to watch its requests). Every
 * context records a video and a trace named after `name`; open `trace.zip` files with
 * `npx playwright show-trace`.
 */
async function withBrowser(name, body) {
  const dir = path.join(ARTIFACTS, name);
  fs.mkdirSync(dir, { recursive: true });
  const browser = await chromium.launch();
  const contexts = [];
  const open = async (url, setup) => {
    const context = await browser.newContext({
      viewport: { width: 1000, height: 700 },
      recordVideo: { dir, size: { width: 1000, height: 700 } },
    });
    await context.tracing.start({ screenshots: true, snapshots: true });
    contexts.push(context);
    const page = await context.newPage();
    page.errors = [];
    page.on('console', (m) => {
      if (m.type() !== 'error') return;
      const text = m.text();
      // The page does not serve /favicon.ico; Datastar reports that 404 without the URL.
      if (text.includes('favicon') || text.startsWith('Failed to load resource')) return;
      page.errors.push(text);
    });
    page.on('pageerror', (e) => page.errors.push(String(e)));
    if (setup) setup(page);
    await page.goto(new URL(url, BASE).href);
    return page;
  };
  try {
    return await body(open);
  } finally {
    for (const [i, context] of contexts.entries()) {
      await context.tracing.stop({ path: path.join(dir, `trace-${i + 1}.zip`) }).catch(() => {});
      await context.close().catch(() => {});
    }
    await browser.close();
  }
}

/** Waits until `selector` holds `text` on `page`. */
async function expectText(page, selector, text, timeout = 8000) {
  await page.locator(selector, { hasText: text }).first().waitFor({ timeout });
}

/** Fills the named command's amount field and presses its button. */
async function submit(page, command, cents) {
  const form = page.locator(`form[data-triad-command='Account.${command}']`);
  await form.locator('input[name=amount_cents]').fill(String(cents));
  await form.locator('button').click();
}

/** Opens the account shown on `page` with an owner and an overdraft limit. */
async function openAccount(page, owner, overdraftCents) {
  await page.fill('input[name=owner]', owner);
  await page.fill('input[name=overdraft_limit_cents]', String(overdraftCents));
  await page.click('text=Open account');
}

module.exports = { ARTIFACTS, BASE, expectText, openAccount, submit, withBrowser };
