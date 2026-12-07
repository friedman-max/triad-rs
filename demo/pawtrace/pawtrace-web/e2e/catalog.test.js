// #46: the back-office product workflow under the real CSP and shared page stream.
const test = require('node:test');
const assert = require('node:assert/strict');
const { BASE, withBrowser, open } = require('./lib');

async function login(page) {
  await page.goto(`${BASE}/admin/login`);
  await page.fill('[name=email]', 'sam@pawtrace.demo');
  await page.fill('[name=password]', 'demo-admin');
  await page.click('button:has-text("Log in")');
  await page.waitForURL(`${BASE}/admin`);
}
async function submit(page, command) {
  const form = page.locator(`form[data-triad-command="Product.${command}"]`);
  assert.deepEqual(await form.evaluate(f => [...f.elements].filter(e => !e.checkValidity()).map(e => [e.name, e.validationMessage])), [], 'form validity');
  const response = page.waitForResponse(r => r.url().includes(`/commands/${command}`));
  await form.locator('button[type=submit]').click();
  await response;
}

test('admin adds, receives, edits, adjusts and archives; shoppers see changes live; stale edits conflict', { timeout: 90_000 }, () => withBrowser(async b => {
  const admin = await open(b);
  const shop = await open(b);
  const sku = `DOG-E2E-${Date.now()}`;
  await login(admin);
  const connected = shop.waitForResponse(r => r.url().includes("/_triad/web/live"));
  await shop.goto(`${BASE}/products`);
  await connected;
  await admin.goto(`${BASE}/admin/inventory`);
  await admin.click('a:has-text("Add product")');
  await admin.fill('[name=sku]', sku);
  await admin.click('button:has-text("Continue")');
  await admin.fill('[name=name]', 'Browser kibble');
  await admin.fill('[name=description]', 'A small bag');
  await admin.selectOption('[name=category]', 'Dog');
  await admin.fill('[name=price]', '0');
  await admin.fill('[name=supplier_id]', 'sup-northwood');
  await admin.fill('[name=images]', '/assets/products/paw-v1.svg');
  await admin.fill('[name=variant_of]', 'SKU-1042');
  await submit(admin, 'List');
  await admin.waitForSelector('.triad-error:has-text("price must be")');
  await admin.fill('[name=price]', '12.50');
  await submit(admin, 'List');
  await admin.click('a:has-text("Manage product")');
  await shop.waitForSelector(`a[href="/products/${sku}"]`);
  await shop.goto(`${BASE}/products/${sku}`);
  await admin.fill('form[data-triad-command="Product.Restock"] [name=qty]', '12');
  await admin.fill('form[data-triad-command="Product.Restock"] [name=reference]', 'Delivery-E2E');
  await submit(admin, 'Restock');
  await shop.waitForSelector('.stock-card:has-text("12")');
  // The whole listing (including its name) is a live ProductDetail region.
  await admin.reload();
  await admin.fill('form[data-triad-command="Product.EditListing"] [name=name]', 'Updated browser kibble');
  await submit(admin, 'EditListing');
  await shop.waitForSelector('h1:has-text("Updated browser kibble")');
  await admin.reload();
  await admin.selectOption('form[data-triad-command="Product.AdjustStock"] [name=reason]', 'Damage');
  await admin.fill('form[data-triad-command="Product.AdjustStock"] [name=change]', '-2');
  await admin.fill('form[data-triad-command="Product.AdjustStock"] [name=note]', 'Torn-E2E');
  await submit(admin, 'AdjustStock');
  await shop.waitForSelector('.stock-card:has-text("10")');
  await admin.waitForSelector('td:has-text("Torn-E2E")');
  const other = await open(b);
  await login(other);
  await admin.reload();
  await other.goto(`${BASE}/admin/inventory/${sku}`);
  await admin.fill('form[data-triad-command="Product.ChangePrice"] [name=price]', '13.00');
  await submit(admin, 'ChangePrice');
  await other.fill('form[data-triad-command="Product.ChangePrice"] [name=price]', '14.00');
  await submit(other, 'ChangePrice');
  await other.waitForSelector('.triad-error:has-text("changed")');
  assert.match(await other.locator('.price-now').textContent(), /13.00/);
  await admin.reload();
  await submit(admin, 'Archive');
  await shop.waitForSelector('text=Archived — no longer for sale.');
  await shop.goto(`${BASE}/products`);
  assert.equal(await shop.locator(`a[href="/products/${sku}"]`).count(), 0);
  assert.deepEqual(admin.errors, []);
  assert.deepEqual(shop.errors, []);
}));
