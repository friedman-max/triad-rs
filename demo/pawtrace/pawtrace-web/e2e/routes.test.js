// Login is a standalone page, a logged-out deep link comes back after sign-in,
// and admin tabs stay on the URL so back and forward work.
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const { BASE, browser, open } = require('./lib');

const VIDEOS = '/opt/cursor/artifacts';

async function withVideo(name, body) {
  fs.mkdirSync(VIDEOS, { recursive: true });
  const b = await browser();
  const page = await open(b, { videoDir: '/tmp/pawtrace-videos' });
  let failed = null;
  try {
    await body(page);
  } catch (error) {
    failed = error;
  }
  const video = page.video();
  await page.context().close();
  if (video) {
    const src = await video.path();
    const dest = path.join(VIDEOS, `pawtrace-${name}.webm`);
    fs.copyFileSync(src, dest);
    console.log(`video ${dest}`);
  }
  await b.close();
  if (failed) throw failed;
}

test('the login page has no nav and the form is centered', { timeout: 60_000 }, () => withVideo('login-layout', async (page) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  for (const path of ['/login', '/signup', '/admin/login']) {
    await page.goto(`${BASE}${path}`);
    assert.strictEqual(await page.locator('nav.shop-nav, nav.sidebar').count(), 0, path);
    const card = page.locator('.auth-card');
    await card.waitFor();
    const box = await card.boundingBox();
    const vp = page.viewportSize();
    const centerX = box.x + box.width / 2;
    const centerY = box.y + box.height / 2;
    assert.ok(Math.abs(centerX - vp.width / 2) < 48, `${path} card x ${centerX}`);
    assert.ok(Math.abs(centerY - vp.height / 2) < 120, `${path} card y ${centerY}`);
    const first = page.locator('input[autofocus]');
    assert.strictEqual(await first.count(), 1, path);
    assert.ok(await first.evaluate((el) => el === document.activeElement), `${path} focuses the first field`);
    const email = page.locator('input[name=email]');
    const emailComplete = path === '/signup' ? 'email' : 'username';
    assert.strictEqual(await email.getAttribute('autocomplete'), emailComplete, path);
    const passwordComplete = path === '/signup' ? 'new-password' : 'current-password';
    assert.strictEqual(await page.locator('input[name=password]').getAttribute('autocomplete'), passwordComplete, path);
  }
  assert.deepStrictEqual(page.errors, []);
}));

test('a logged-out deep link returns there after staff sign-in', { timeout: 60_000 }, () => withVideo('deep-link-login', async (page) => {
  const order = `${BASE}/admin/orders/ord_1001`;
  await page.goto(order);
  await page.waitForURL(/\/admin\/login\?next=/);
  assert.match(page.url(), /ord_1001/);
  assert.strictEqual(await page.locator('nav.sidebar').count(), 0);
  await page.fill('input[name=email]', 'sam@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(/\/admin\/orders\/ord_1001$/);
  assert.match(await page.locator('main').innerText(), /ord_1001/);
  await page.reload();
  assert.match(page.url(), /\/admin\/orders\/ord_1001$/);
  assert.match(await page.locator('main').innerText(), /ord_1001/);
  assert.deepStrictEqual(page.errors, []);
}));

test('back and forward across admin order tabs keep the same view', { timeout: 60_000 }, () => withVideo('admin-history', async (page) => {
  await page.goto(`${BASE}/admin/login`);
  await page.fill('input[name=email]', 'sam@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(`${BASE}/admin`);

  await page.goto(`${BASE}/admin/orders`);
  await page.click('a.tab:has-text("To ship")');
  await page.waitForURL(/status=Paid/);
  await page.click('a.tab:has-text("Shipped")');
  await page.waitForURL(/status=Shipped/);
  await page.goBack();
  await page.waitForURL(/status=Paid/);
  assert.match(await page.locator('a.tab[aria-current=page]').innerText(), /To ship/);
  await page.goForward();
  await page.waitForURL(/status=Shipped/);
  assert.match(await page.locator('a.tab[aria-current=page]').innerText(), /Shipped/);

  await page.goto(`${BASE}/admin/orders?status=Placed&page=1`);
  await page.reload();
  assert.match(page.url(), /status=Placed/);
  assert.deepStrictEqual(page.errors, []);
}));
