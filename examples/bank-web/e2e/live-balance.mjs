// Two browser tabs on one account: a deposit in one updates the projected balance in both.
// The balance is the live Balance query, not the aggregate view.
// Run the server first (`PORT=3000 cargo run -p bank-web`), then:
//   node examples/bank-web/e2e/live-balance.mjs http://127.0.0.1:3000
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { chromium } = require("playwright");

const base = process.argv[2] ?? "http://127.0.0.1:3000";
const id = `live-${Date.now()}`;
const browser = await chromium.launch({ channel: "chrome" });
const errors = [];
const open = async () => {
  const page = await (await browser.newContext()).newPage();
  page.on("console", (m) => {
    if (m.type() !== "error") return;
    const text = m.text();
    // The page does not serve /favicon.ico. Datastar reports that 404 as a console error
    // without the URL. A missing favicon is not a failed balance update.
    if (text.includes("favicon") || text.startsWith("Failed to load resource")) return;
    errors.push(text);
  });
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(`${base}/accounts/${id}`);
  return page;
};
const expectText = async (page, selector, text) => {
  await page.locator(selector, { hasText: text }).first().waitFor({ timeout: 8000 });
};

try {
  const a = await open();
  const b = await open();
  await a.fill("input[name=owner]", "ada");
  await a.fill("input[name=overdraft_limit_cents]", "0");
  await a.click("text=Open account");
  await expectText(a, "[data-query=Balance] .amount", "$0.00");
  await expectText(b, "[data-query=Balance] .amount", "$0.00");

  await a.locator("form[data-triad-command='Account.Deposit'] input[name=amount_cents]").fill("2500");
  await a.click("button:has-text('Deposit')");
  await expectText(a, "[data-query=Balance] .amount", "$25.00");
  await expectText(b, "[data-query=Balance] .amount", "$25.00");
  if (errors.length) throw new Error(`browser errors:\n${errors.join("\n")}`);
  console.log("live balance ok: two tabs both show the projected balance");
} finally {
  await browser.close();
}
