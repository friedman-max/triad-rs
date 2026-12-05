// The shop's interactive paths in a real browser, under the real Content Security Policy:
// Datastar is the only script.
const test = require('node:test');
const assert = require('node:assert');
const { BASE, withBrowser, open } = require('./lib');

async function fillCheckout(page, { postal, card }) {
  await page.fill('#checkout-name', 'Ada Lovelace');
  await page.fill('#checkout-email', 'ada@example.com');
  await page.fill('#checkout-address', '1 Main St');
  await page.fill('#checkout-city', 'Vancouver');
  await page.fill('#checkout-postal_code', postal);
  await page.fill('#checkout-card_number', card);
  await page.click('button:has-text("Place order")');
}

/** Submits the product page's add form and waits for the command's answer. */
async function submitAdd(page, qty) {
  if (qty) await page.fill('input[name=qty]', String(qty));
  const answered = page.waitForResponse((r) => r.url().includes('/commands/AddItem'));
  await page.click('button:has-text("Add to cart")');
  await answered;
}

async function addToCart(page, sku, qty) {
  await page.goto(`${BASE}/products/${sku}`);
  const badge = page.locator('.cart-count');
  const before = (await badge.count()) ? Number(await badge.textContent()) : 0;
  await submitAdd(page, qty);
  await page.waitForSelector(`.cart-count:has-text("${before + (qty || 1)}")`);
}

test('add to cart updates the badge, the cart steppers work, an approved card pays', { timeout: 60_000 }, () => withBrowser(async (b) => {
  const page = await open(b);
  await addToCart(page, 'SKU-1042', 2);
  await addToCart(page, 'SKU-2010');

  await page.goto(`${BASE}/cart`);
  await page.click('button[aria-label^="One more Feather"]');
  await page.waitForFunction(() => document.querySelectorAll('.cart-line .qty-value')[1]?.textContent.trim() === '2');
  await page.click('button[aria-label^="One less Feather"]');
  await page.waitForFunction(() => document.querySelectorAll('.cart-line .qty-value')[1]?.textContent.trim() === '1');

  await page.click('a:has-text("Check out")');
  await page.waitForSelector('#checkout-name');
  await fillCheckout(page, { postal: '12345', card: '4242 4242 4242 4242' });
  const error = page.locator('.triad-error:not(:empty)');
  await error.waitFor();
  assert.match(await error.textContent(), /postal code/i, 'decide rejects it and the error is patched in');

  await page.fill('#checkout-postal_code', 'V5L 3X2');
  await page.click('button:has-text("Place order")');
  await page.waitForURL(/\/orders\/ord_/);
  await page.waitForSelector('text=Your order is paid');
  assert.strictEqual(await page.locator('.cart-count').count(), 0, 'the paid order emptied the cart');

  await page.goto(`${BASE}/account/orders`);
  assert.strictEqual(await page.locator('#order-history tbody tr').count(), 1);
  assert.deepStrictEqual(page.errors, []);
}));

test('a declined card cancels the order and reopens the cart', { timeout: 60_000 }, () => withBrowser(async (b) => {
  const page = await open(b);
  await addToCart(page, 'SKU-4001');
  await page.goto(`${BASE}/checkout`);
  await fillCheckout(page, { postal: 'V5L 3X2', card: '4000 0000 0000 0002' });
  await page.waitForURL(/\/orders\/ord_/);
  await page.waitForSelector('text=Payment failed, so the order was cancelled');
  await page.click('a:has-text("Try another card")');
  await page.waitForSelector('text=Your card was declined');
  assert.strictEqual(await page.locator('.cart-line').count(), 1, 'the line is still in the cart');
  assert.strictEqual(await page.textContent('.cart-count'), '1');
  assert.deepStrictEqual(page.errors, []);
}));

test('asking for more than is in stock says how many are left', { timeout: 60_000 }, () => withBrowser(async (b) => {
  const page = await open(b);
  await page.goto(`${BASE}/products/SKU-3002`);
  await submitAdd(page, 20);
  await page.goto(`${BASE}/cart`);
  await page.waitForSelector('text=/Only \\d+ of .* left/');
  assert.strictEqual(await page.locator('.cart-line').count(), 0, 'the line was taken out');
  assert.deepStrictEqual(page.errors, []);
}));

test('the theme toggle switches to dark and remembers it', { timeout: 60_000 }, () => withBrowser(async (b) => {
  const page = await open(b);
  await page.goto(BASE);
  await page.click('button[aria-label="Dark theme"]');
  await page.waitForSelector('.app[data-theme="dark"]');
  await page.reload();
  assert.strictEqual(await page.getAttribute('.app', 'data-theme'), 'dark');
}));

test('on a phone the catalog fits the screen and search works', { timeout: 60_000 }, () => withBrowser(async (b) => {
  const page = await open(b, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await page.goto(BASE);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  assert.ok(overflow <= 0, `the page scrolls sideways by ${overflow}px`);
  await page.fill('input[type=search]', 'kibble');
  await page.press('input[type=search]', 'Enter');
  await page.waitForURL(/\/search\?q=kibble/);
  assert.ok((await page.locator('.product-card').count()) > 0);
}));
