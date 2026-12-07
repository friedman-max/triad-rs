// Customer accounts, cart merge, the delayed card provider, and the back office.
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const { ARTIFACTS, BASE, browser, open } = require('./lib');

const VIDEOS = ARTIFACTS;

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
  // The recording is finished when the context closes, not when the page does.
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

async function submitAdd(page, qty) {
  if (qty) await page.fill('input[name=qty]', String(qty));
  const answered = page.waitForResponse((r) => r.url().includes('/commands/AddItem'));
  await page.click('button:has-text("Add to cart")');
  await answered;
}

async function addToCart(page, sku) {
  await page.goto(`${BASE}/products/${sku}`);
  const badge = page.locator('.cart-count');
  const before = (await badge.count()) ? Number(await badge.textContent()) : 0;
  await submitAdd(page);
  await page.waitForSelector(`.cart-count:has-text("${before + 1}")`);
}

async function fillCheckout(page, card) {
  await page.fill('#checkout-name', 'Ada Lovelace');
  await page.fill('#checkout-email', 'ada@example.com');
  await page.fill('#checkout-address', '1 Main St');
  await page.fill('#checkout-city', 'Vancouver');
  await page.fill('#checkout-postal_code', 'V5L 3X2');
  await page.fill('#checkout-card_number', card);
  await page.click('button:has-text("Place order")');
}

test('a guest checks out and watches the card get approved', { timeout: 60_000 }, () => withVideo('guest-checkout', async (page) => {
  await addToCart(page, 'SKU-1042');
  await page.goto(`${BASE}/checkout`);
  await fillCheckout(page, '4242 4242 4242 4242');
  await page.waitForURL(/\/orders\/ord_/);
  await page.waitForSelector('text=Awaiting approval');
  await page.waitForSelector('text=Your order is paid', { timeout: 20_000 });
  assert.strictEqual(await page.locator('.cart-count').count(), 0);
  assert.deepStrictEqual(page.errors, []);
}));

test('signing up keeps the guest cart, and logging in merges another one', { timeout: 90_000 }, () => withVideo('cart-merge', async (page) => {
  await addToCart(page, 'SKU-1042');
  await page.goto(`${BASE}/signup`);
  const email = `ada.${Date.now()}@example.com`;
  await page.fill('input[name=name]', 'Ada Lovelace');
  await page.fill('input[name=email]', email);
  await page.fill('input[name=password]', 'demo-shopper');
  await page.click('button:has-text("Create account")');
  await page.waitForURL(/\/account$/);
  await page.goto(`${BASE}/cart`);
  assert.strictEqual(await page.locator('.cart-line').count(), 1, 'sign-up keeps the guest cart');

  await page.goto(`${BASE}/account`);
  await page.locator('form[action="/logout"] button').click();
  await page.waitForURL(`${BASE}/`);
  await addToCart(page, 'SKU-2010');
  await page.goto(`${BASE}/login`);
  await page.fill('input[name=email]', email);
  await page.fill('input[name=password]', 'demo-shopper');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(/\/account$/);
  await page.goto(`${BASE}/cart`);
  assert.strictEqual(await page.locator('.cart-line').count(), 2, 'login merged the guest line into the account cart');

  await page.goto(`${BASE}/checkout`);
  await fillCheckout(page, '4242 4242 4242 4242');
  await page.waitForURL(/\/orders\/ord_/);
  await page.waitForSelector('text=Your order is paid');
  await page.goto(`${BASE}/account/orders`);
  assert.ok(await page.locator('#order-history tbody tr').count() >= 1);
  assert.deepStrictEqual(page.errors, []);
}));

test('a timeout card shows awaiting approval, then cancels without reopening the cart', { timeout: 60_000 }, () => withVideo('payment-timeout', async (page) => {
  await addToCart(page, 'SKU-2010');
  await page.goto(`${BASE}/checkout`);
  await fillCheckout(page, '4000 0000 0000 0003');
  await page.waitForURL(/\/orders\/ord_/);
  await page.waitForSelector('text=Awaiting approval');
  await page.screenshot({ path: path.join(ARTIFACTS, 'pawtrace-timeout-awaiting.png'), fullPage: true });
  await page.waitForSelector('text=The payment timed out, so the order was cancelled', { timeout: 20_000 });
  await page.screenshot({ path: path.join(ARTIFACTS, 'pawtrace-timeout-cancelled.png'), fullPage: true });
  assert.strictEqual(await page.locator('.cart-count').count(), 0, 'a timeout abandons the cart');
  assert.strictEqual(await page.locator('text=Try another card').count(), 0);
  assert.deepStrictEqual(page.errors, []);
}));

test('a declined card shows awaiting approval, then cancels and reopens the cart', { timeout: 60_000 }, () => withVideo('payment-declined', async (page) => {
  await addToCart(page, 'SKU-4001');
  await page.goto(`${BASE}/checkout`);
  await fillCheckout(page, '4000 0000 0000 0002');
  await page.waitForURL(/\/orders\/ord_/);
  await page.waitForSelector('text=Awaiting approval');
  await page.waitForSelector('text=Payment failed, so the order was cancelled');
  await page.click('a:has-text("Try another card")');
  await page.waitForSelector('.cart-line');
  assert.deepStrictEqual(page.errors, []);
}));

test('an admin sees a pending payment, and support cannot change a price', { timeout: 90_000 }, () => withVideo('admin-roles', async (page) => {
  await page.goto(`${BASE}/admin`);
  await page.waitForURL(/\/admin\/login/);

  const shopper = await page.context().newPage();
  await addToCart(shopper, 'SKU-1042');
  await shopper.goto(`${BASE}/checkout`);
  await fillCheckout(shopper, '4242 4242 4242 4242');
  await shopper.waitForURL(/\/orders\/ord_/);
  await shopper.waitForSelector('text=Awaiting approval');
  const orderId = new URL(shopper.url()).pathname.split('/').pop();

  await page.fill('input[name=email]', 'sam@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(`${BASE}/admin`);
  await page.goto(`${BASE}/admin/payments`);
  await page.waitForSelector(`text=${orderId}`);
  await shopper.waitForSelector('text=Your order is paid');
  await page.reload();
  assert.strictEqual(await page.locator(`text=${orderId}`).count(), 0, 'the pending list drops the order once it settles');

  await page.goto(`${BASE}/admin/orders/${orderId}`);
  assert.match(await page.locator('section:has(#o-audit)').innerText(), /process:|Paid|Requested|Placed/);
  // The shopper's live order holds SSE connections. Close it before the next posts.
  await shopper.close();

  await page.locator('form[action="/admin/logout"] button').click();
  await page.waitForURL(/\/admin\/login/);
  await page.fill('input[name=email]', 'jules@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-support');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(/\/admin$/);
  await page.goto(`${BASE}/admin/inventory/SKU-3002`);
  const refused = await page.request.post(
    `${BASE}/admin/forms/products/SKU-3002/commands/ChangePrice`,
    {
      headers: {
        'content-type': 'application/x-www-form-urlencoded',
        'datastar-request': 'true',
      },
      data: 'price=34.99&_triad_key=deny1&_triad_view=price',
      timeout: 10_000,
    },
  );
  assert.match(await refused.text(), /Your role cannot do that/);
  // Support reads stock, but the page offers no price, listing or stock form to change it.
  await page.waitForSelector('#p-stock');
  for (const label of ['Change price', 'Save listing', 'Receive stock', 'Adjust stock']) {
    assert.strictEqual(await page.locator(`button:has-text("${label}")`).count(), 0, label);
  }
  assert.deepStrictEqual(page.errors, []);
}));

test('an admin changes a price in dollars, and the tour explains the delayed charge', { timeout: 60_000 }, () => withVideo('price-and-tour', async (page) => {
  await page.goto(`${BASE}/admin/login`);
  await page.fill('input[name=email]', 'sam@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(`${BASE}/admin`);
  await page.goto(`${BASE}/admin/inventory/SKU-4002`);
  await page.fill('input[id="price-SKU-4002"]', '12.5');
  await page.screenshot({ path: path.join(ARTIFACTS, 'pawtrace-price-form.png'), fullPage: true });
  const answered = page.waitForResponse((r) => r.url().includes('/commands/ChangePrice'));
  await page.click('button:has-text("Change price")');
  await answered;
  await page.waitForSelector('.price-now:has-text("$12.50")');
  await page.goto(`${BASE}/_triad/tour/checkout`);
  await page.waitForSelector('text=Payment.Request');
  await page.screenshot({ path: path.join(ARTIFACTS, 'pawtrace-tour-checkout.png'), fullPage: true });
  assert.deepStrictEqual(page.errors, []);
}));
