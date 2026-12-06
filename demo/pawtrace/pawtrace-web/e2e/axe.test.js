// axe on every gallery example in both themes, on the gallery's own pages, and on every page
// of the shop and the back office.
const test = require('node:test');
const assert = require('node:assert');
const { BASE, withBrowser, open, violations } = require('./lib');

const GALLERY = `${BASE}/_triad/components`;

// Shop pages a guest can open. Seeded orders belong to other customers, so `/orders/ord_…`
// is a 404 for this browser; the checkout flow covers that page while signed in as its owner.
const SHOP = [
  '/', '/products', '/products/dog', '/search?q=kibble', '/search?q=zzzz', '/products/SKU-1042', '/products/SKU-3002',
  '/cart', '/checkout', '/login', '/signup', '/login/forgot', '/account', '/account/orders', '/account/addresses',
];
const TOUR = [
  '/_triad/tour', '/_triad/tour/add-to-cart', '/_triad/tour/checkout', '/_triad/tour/declined',
  '/_triad/tour/restock', '/_triad/tour/live-dashboard',
];
const ADMIN = [
  '/admin/login',
  '/admin', '/admin/orders', '/admin/orders/ord_1001', '/admin/orders/ord_1064', '/admin/payments',
  '/admin/customers', '/admin/customers/cus_maya', '/admin/inventory', '/admin/inventory?low=true',
  '/admin/inventory/SKU-3002', '/admin/purchase-orders', '/admin/purchase-orders/PO-2303',
  '/admin/suppliers', '/admin/analytics', '/admin/audit',
];

async function asAdmin(page) {
  await page.goto(`${BASE}/admin/login`);
  await page.fill('input[name=email]', 'sam@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(`${BASE}/admin`);
}

test('every gallery example passes axe in light and dark', { timeout: 600_000 }, () => withBrowser(async (b) => {
  const page = await open(b, { axe: true });
  await page.goto(GALLERY);
  const components = await page.$$eval('a[href^="/_triad/components/"]', (links) =>
    [...new Set(links.map((a) => a.getAttribute('href')))].filter((h) => !h.includes('.')),
  );
  assert.ok(components.length > 30, `found ${components.length} components`);
  const problems = [];
  let frames = 0;
  for (const component of components) {
    await page.goto(BASE + component);
    for (const line of await violations(page)) problems.push(`${component}: ${line}`);
    const examples = await page.$$eval('iframe.g-frame[loading=lazy]', (fs) => fs.map((f) => f.getAttribute('src')));
    for (const src of examples) {
      for (const theme of ['light', 'dark']) {
        frames += 1;
        await page.goto(`${BASE}${src}&theme=${theme}`);
        for (const line of await violations(page, { fragment: true })) problems.push(`${src} [${theme}]: ${line}`);
      }
    }
  }
  console.log(`axe: ${components.length} component pages, ${frames} example frames`);
  assert.deepStrictEqual(problems, []);
  assert.deepStrictEqual(page.errors, [], 'no script errors on any gallery page');
}));

for (const theme of ['light', 'dark']) {
  test(`every shop and back office page passes axe (${theme})`, { timeout: 600_000 }, () => withBrowser(async (b) => {
    const page = await open(b, { theme, axe: true });
    const problems = [];
    for (const path of SHOP) {
      const response = await page.goto(BASE + path);
      assert.ok(response.status() < 500, `${path}: ${response.status()}`);
      await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
      await page.waitForFunction(() => !document.querySelector('.lazy-panel[aria-busy=true]'), null, { timeout: 5000 });
      for (const line of await violations(page)) problems.push(`${path}: ${line}`);
    }
    await asAdmin(page);
    for (const path of ADMIN) {
      const response = await page.goto(BASE + path);
      assert.ok(response.ok(), `${path}: ${response.status()}`);
      // Panels below the fold load as they scroll in: check them too.
      await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
      await page.waitForFunction(() => !document.querySelector('.lazy-panel[aria-busy=true]'), null, { timeout: 5000 });
      for (const line of await violations(page)) problems.push(`${path}: ${line}`);
    }
    for (const path of TOUR) {
      const response = await page.goto(BASE + path);
      assert.ok(response.ok(), `${path}: ${response.status()}`);
      for (const line of await violations(page)) problems.push(`${path}: ${line}`);
    }
    assert.deepStrictEqual(problems, []);
    assert.deepStrictEqual(page.errors, [], 'no script errors on any page');
  }));
}

test('the playground starts from the example and renders each change', { timeout: 60_000 }, () => withBrowser(async (b) => {
  const page = await open(b);
  await page.goto(`${GALLERY}/stat_tile`);
  assert.strictEqual(await page.inputValue('#prop-label'), 'Revenue today');
  assert.strictEqual(await page.inputValue('#prop-format'), 'Money');
  await page.fill('#prop-label', 'Orders today');
  const frame = page.frameLocator('iframe.g-frame').first();
  await frame.locator('text=Orders today').waitFor();
  await page.selectOption('select[data-bind=ex]', 'plain');
  await page.waitForFunction(() => document.querySelector('#prop-label').value === 'Open follow-ups');
  assert.deepStrictEqual(page.errors, []);
}));
