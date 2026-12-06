// The back office's interactive paths in a real browser, under the real Content Security
// Policy: tables whose sort, filter and page stay in the URL, every form, and live updates.
const test = require('node:test');
const assert = require('node:assert');
const { BASE, withBrowser, open } = require('./lib');

const T = { timeout: 60_000 };

async function asAdmin(page) {
  await page.goto(`${BASE}/admin/login`);
  await page.fill('input[name=email]', 'sam@pawtrace.demo');
  await page.fill('input[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(`${BASE}/admin`);
}

/** Submits the form `button` is in and waits for the command's answer. */
async function submit(page, button) {
  const answered = page.waitForResponse((r) => r.url().includes('/commands/'));
  await page.click(button);
  return answered;
}

test('the overview renders its panels on the first response, and the KPIs follow new orders', T, () => withBrowser(async (b) => {
  const admin = await open(b);
  await asAdmin(admin);
  const served = await (await admin.request.get(`${BASE}/admin`)).text();
  assert.ok(served.includes('id="panel-reorder"') && served.includes('id="panel-latest"'), 'panels are in the first response');
  assert.strictEqual(served.includes('class="lazy-panel"'), false);
  await admin.goto(`${BASE}/admin`);
  assert.ok(await admin.locator('#panel-reorder a').count() > 0);
  const orders = async () => Number((await admin.locator('.stat-tile').nth(1).locator('.stat-value').textContent()).replace(/\D/g, ''));
  const before = await orders();

  // A shopper orders in another tab; the KPI follows over the live query.
  const shop = await open(b);
  await shop.goto(`${BASE}/products/SKU-2010`);
  const added = shop.waitForResponse((r) => r.url().includes('/commands/AddItem'));
  await shop.click('button:has-text("Add to cart")');
  await added;
  await shop.goto(`${BASE}/checkout`);
  for (const [k, v] of [['name', 'Ada L'], ['email', 'ada@example.com'], ['address', '1 Main'], ['city', 'Vancouver'], ['postal_code', 'V5L 3X2'], ['card_number', '4242 4242 4242 4242']]) {
    await shop.fill(`#checkout-${k}`, v);
  }
  await shop.click('button:has-text("Place order")');
  await shop.waitForSelector('text=Your order is paid');
  await admin.waitForFunction(async (n) => {
    const v = document.querySelectorAll('.stat-tile .stat-value')[1]?.textContent.replace(/\D/g, '');
    return Number(v) > n;
  }, before);
  assert.deepStrictEqual(admin.errors, []);
}));

test('the orders table sorts, filters and pages in place', T, () => withBrowser(async (b) => {
  const page = await open(b);
  await asAdmin(page);
  await page.goto(`${BASE}/admin/orders`);
  await page.click('th a.sort-link:has-text("Total")');
  await page.waitForURL(/sort=total&dir=asc/);
  await page.waitForSelector('th[aria-sort=ascending]:has-text("Total")');
  await page.click('th a.sort-link:has-text("Total")');
  await page.waitForURL(/sort=total&dir=desc/);
  await page.waitForSelector('th[aria-sort=descending]:has-text("Total")');
  await page.goBack();
  await page.waitForURL(/dir=asc/);
  await page.waitForSelector('th[aria-sort=ascending]:has-text("Total")');
  await page.click('a.page-link[aria-label="Page 2"]');
  await page.waitForURL(/page=2/);
  await page.waitForSelector('a.page-link[aria-current=page]:has-text("2")');
  await page.fill('#orders-q', 'Victoria');
  await page.press('#orders-q', 'Enter');
  await page.waitForURL(/q=Victoria/);
  await page.waitForFunction(() => [...document.querySelectorAll('#orders tbody tr td:nth-child(4)')].every((td) => td.textContent.includes('Victoria')));
  assert.deepStrictEqual(page.errors, []);
}));

test('an order ships, then is delivered', T, () => withBrowser(async (b) => {
  const page = await open(b);
  await asAdmin(page);
  await page.goto(`${BASE}/admin/orders?status=Paid`);
  const id = (await page.locator('#orders tbody tr a').first().textContent()).trim();
  await page.goto(`${BASE}/admin/orders/${id}`);
  await page.selectOption('select[name=carrier]', 'Purolator');
  await submit(page, 'button:has-text("Mark shipped")');
  await page.waitForSelector('button:has-text("Mark delivered")');
  await submit(page, 'button:has-text("Mark delivered")');
  await page.waitForSelector('text=Delivered. Nothing left to do.');
  assert.deepStrictEqual(page.errors, []);
}));

test('a customer gets a note and a follow-up, which is then done', T, () => withBrowser(async (b) => {
  const page = await open(b);
  await asAdmin(page);
  await page.goto(`${BASE}/admin/customers/cus_noah`);
  await page.fill('textarea[name=body]', 'Asked about grain-free food.');
  await submit(page, 'button:has-text("Add note")');
  await page.waitForSelector('.timeline >> text=Asked about grain-free food.'); // the live profile
  assert.strictEqual(await page.inputValue('textarea[name=body]'), '', 'a fresh form');

  await page.fill('input[name=note]', 'Send grain-free samples');
  await submit(page, 'button:has-text("Schedule follow-up")');
  await page.waitForSelector('text=Follow-up scheduled');
  assert.ok(!(await page.isVisible('button:has-text("Schedule follow-up")')), 'the spent form is hidden');
  await page.fill('input[name=outcome]', 'Samples sent');
  await submit(page, 'button:has-text("Done")');
  await page.waitForSelector('.follow-up-due:has-text("Done")');
  assert.deepStrictEqual(page.errors, []);
}));

test('a price is typed in dollars and sent in cents; decide rejects zero', T, () => withBrowser(async (b) => {
  const page = await open(b);
  await asAdmin(page);
  await page.goto(`${BASE}/admin/inventory/SKU-4002`);
  await page.fill('input[id="price-SKU-4002"]', '12.5');
  await submit(page, 'button:has-text("Change price")');
  await page.waitForSelector('.price-now:has-text("$12.50")');
  await page.fill('input[id="price-SKU-4002"]', '0');
  await page.evaluate(() => document.querySelector('input[id="price-SKU-4002"]').removeAttribute('min'));
  await submit(page, 'button:has-text("Change price")');
  await page.waitForSelector('.triad-error:has-text("price must be between")');
  assert.deepStrictEqual(page.errors, []);
}));

test('a purchase order is drafted from the reorder list, sent and received into stock', T, () => withBrowser(async (b) => {
  const page = await open(b);
  await asAdmin(page);
  await page.goto(`${BASE}/admin/purchase-orders`);
  const row = page.locator('.reorder-row').first();
  const sku = (await row.locator('a').first().getAttribute('href')).split('/').pop();
  await submit(page, '.reorder-row >> nth=0 >> button:has-text("Draft PO")');
  await row.locator('text=drafted').waitFor();
  await row.locator('a:has-text("Open it")').click();
  await submit(page, 'button:has-text("Send to supplier")');
  await page.waitForSelector('button:has-text("Receive")');
  await submit(page, 'button:has-text("Receive")');
  await page.waitForSelector('text=on the shelf');
  await page.goto(`${BASE}/admin/inventory/${sku}`);
  await page.waitForSelector('#movements >> text=PO-');
  assert.deepStrictEqual(page.errors, []);
}));

test('a supplier registers; a bad lead time is refused first', T, () => withBrowser(async (b) => {
  const page = await open(b);
  await asAdmin(page);
  await page.goto(`${BASE}/admin/suppliers`);
  const form = page.locator('form[data-triad-command="Supplier.Register"]');
  await form.locator('input[name=name]').fill('Paws Wholesale');
  await form.locator('input[name=email]').fill('hi@paws.example');
  await form.locator('input[name=lead_time_days]').fill('200');
  await submit(page, 'button:has-text("Register supplier")');
  await form.locator('.triad-error:has-text("lead time must be")').waitFor();
  await form.locator('input[name=lead_time_days]').fill('4');
  await submit(page, 'button:has-text("Register supplier")');
  await page.waitForSelector('text=Supplier registered');
  assert.deepStrictEqual(page.errors, []);
}));
