// Browser smoke test for bank-web: two windows on one account, a form in one, live in both.
// Run the server first (`PORT=3000 cargo run -p bank-web`), then:
//   node examples/bank-web/e2e/smoke.mjs http://127.0.0.1:3000
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { chromium } = require("playwright");

const base = process.argv[2] ?? "http://127.0.0.1:3000";
const id = `e2e-${Date.now()}`;
const browser = await chromium.launch();
const errors = [];
const open = async () => {
  const page = await (await browser.newContext()).newPage();
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(`${base}/accounts/${id}`);
  return page;
};
const expectText = async (page, selector, text) => {
  await page.locator(selector, { hasText: text }).first().waitFor({ timeout: 5000 });
};

try {
  const a = await open();
  const b = await open();
  await a.fill("input[name=owner]", "ada");
  await a.fill("input[name=overdraft_limit_cents]", "500");
  await a.click("text=Open account");
  await expectText(a, ".amount", "$0.00");
  await expectText(b, ".amount", "$0.00");

  await a.locator("form[data-triad-command='Account.Deposit'] input[name=amount_cents]").fill("1234");
  await a.click("button:has-text('Deposit')");
  await expectText(b, ".amount", "$12.34");
  const cleared = await a
    .locator("form[data-triad-command='Account.Deposit'] input[name=amount_cents]")
    .inputValue();
  if (cleared !== "") throw new Error(`deposit input not cleared: ${cleared}`);

  await b.locator("form[data-triad-command='Account.Withdraw'] input[name=amount_cents]").fill("999999");
  await b.click("button:has-text('Withdraw')");
  await expectText(b, ".triad-error", "insufficient");
  await expectText(a, ".amount", "$12.34");

  await b.locator("form[data-triad-command='Account.Withdraw'] input[name=amount_cents]").fill("1500");
  await b.click("button:has-text('Withdraw')");
  await expectText(a, ".amount", "-$2.66");
  if (errors.length) throw new Error(`browser errors:\n${errors.join("\n")}`);
  console.log("smoke ok: open, deposit, rejected withdraw, overdraft; both windows live");
} finally {
  await browser.close();
}
