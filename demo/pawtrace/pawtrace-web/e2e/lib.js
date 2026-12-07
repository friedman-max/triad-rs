// Shared by the browser tests: the server's address, a browser, and axe.
const path = require('node:path');
const { chromium } = require('playwright');

const BASE = process.env.PAWTRACE_URL || 'http://127.0.0.1:3000';
// Videos and screenshots from the flow tests. Set PAWTRACE_ARTIFACTS to keep them elsewhere.
const ARTIFACTS = process.env.PAWTRACE_ARTIFACTS || path.join(require('node:os').tmpdir(), 'pawtrace-artifacts');
const AXE = require.resolve('axe-core/axe.min.js', { paths: [__dirname] });

// WCAG 2.2 A and AA plus axe's best practices.
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'];

async function browser() {
  return chromium.launch();
}

/** A page whose console errors and uncaught exceptions are collected in `page.errors`. */
// `axe: true` lets axe's script past the page's Content Security Policy; flow tests leave it
// off so they run under the real policy.
async function open(b, options = {}) {
  const { theme, axe, videoDir, ...rest } = options;
  const context = await b.newContext({
    viewport: { width: 1280, height: 900 },
    bypassCSP: !!axe,
    recordVideo: videoDir ? { dir: videoDir, size: { width: 1280, height: 900 } } : undefined,
    // axe reads colours as they are now; with motion reduced, no fade is caught half way.
    reducedMotion: axe ? 'reduce' : 'no-preference', ...rest });
  if (theme) {
    await context.addCookies([{ name: 'pt_theme', value: theme, url: BASE }]);
  }
  const page = await context.newPage();
  page.errors = [];
  page.on('console', (m) => m.type() === 'error' && page.errors.push(m.text()));
  page.on('pageerror', (e) => page.errors.push(e.message));
  return page;
}

// Rules about a whole page (one h1, a main landmark, all content in landmarks, a skip link's
// target). A gallery frame shows one component on its own, so they do not apply there.
const PAGE_RULES = ['page-has-heading-one', 'landmark-one-main', 'region', 'skip-link'];

/** axe's violations on the loaded page, one line each. `fragment: true` for a gallery frame. */
async function violations(page, { fragment = false } = {}) {
  await page.addScriptTag({ path: AXE });
  const rules = Object.fromEntries((fragment ? PAGE_RULES : []).map((r) => [r, { enabled: false }]));
  const result = await page.evaluate(
    ([tags, rules]) => window.axe.run(document, { runOnly: { type: 'tag', values: tags }, rules }),
    [TAGS, rules],
  );
  return result.violations.flatMap((v) =>
    v.nodes.map((n) => `${v.id} (${v.impact}): ${n.target.join(' ')}: ${n.failureSummary.split('\n').slice(1).join(' ').trim()}`),
  );
}

/** Runs `body` with a fresh browser and always closes it, so a failure cannot hang the run. */
async function withBrowser(body) {
  const b = await browser();
  try {
    return await body(b);
  } finally {
    await b.close();
  }
}

module.exports = { ARTIFACTS, BASE, browser, open, violations, withBrowser, path };
