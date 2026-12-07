// Browse the dev dashboard from an aggregate type to a stream to an event.
// Nothing is typed: every id is a link. Also checks the query's id select, how a 401 from
// Run is shown, and the "waiting at position" line for an open hole.
//
//   PORT=18741 cargo run -p bank-web
//   curl -s -X POST "http://127.0.0.1:18741/api/accounts/acc-e2e/commands" \
//     -H 'content-type: application/json' -H 'Datastar-Request: true' \
//     -d '{"Open":{"owner":"ada","overdraft_limit_cents":0}}'
//   curl -s -X POST "http://127.0.0.1:18741/api/accounts/acc-e2e/commands" \
//     -H 'content-type: application/json' -H 'Datastar-Request: true' \
//     -d '{"Deposit":{"amount_cents":500}}'
//   node crates/triad-http/e2e/explorer.mjs http://127.0.0.1:18741
//
// Screenshots and the video are written to /opt/cursor/artifacts when that
// directory exists, otherwise to ./explorer-artifacts.
import { createRequire } from "node:module";
import { copyFileSync, mkdirSync } from "node:fs";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");

const base = process.argv[2] ?? "http://127.0.0.1:18741";
const out = process.env.EXPLORER_ARTIFACTS ?? "/opt/cursor/artifacts";
mkdirSync(out, { recursive: true });

const browser = await chromium.launch({ slowMo: 150 });
const context = await browser.newContext({
  recordVideo: { dir: out, size: { width: 1280, height: 800 } },
  viewport: { width: 1280, height: 800 },
});
const page = await context.newPage();
const errors = [];
page.on("pageerror", (error) => errors.push(String(error)));

try {
  await page.goto(`${base}/_triad/x/streams`);
  await page.getByRole("link", { name: "Account", exact: true }).click();
  await page.waitForURL("**/_triad/x/streams/Account");
  await page.screenshot({ path: `${out}/explorer-streams.png`, fullPage: true });
  await page.waitForTimeout(600);

  await page.getByRole("link", { name: "acc-e2e", exact: true }).click();
  await page.waitForURL("**/_triad/x/streams/Account/acc-e2e");
  await page.screenshot({ path: `${out}/explorer-stream.png`, fullPage: true });
  await page.getByRole("link", { name: "Opened", exact: true }).click();
  await page.waitForURL("**/_triad/x/event/**");
  await page.locator("summary", { hasText: "payload" }).click();
  await page.locator("pre").first().waitFor({ state: "visible" });
  await page.screenshot({ path: `${out}/explorer-event.png`, fullPage: true });

  await page.getByRole("link", { name: "trace", exact: true }).click();
  await page.waitForURL("**/_triad/x/trace/**");
  await page.getByRole("link", { name: "Opened", exact: true }).waitFor();
  await page.screenshot({ path: `${out}/explorer-trace.png`, fullPage: true });

  await page.goto(`${base}/_triad#stream/Account/acc-e2e`);
  await page.getByRole("heading", { name: "acc-e2e" }).waitFor();
  await page.screenshot({ path: `${out}/explorer-hash-stream.png`, fullPage: true });
  await page.getByRole("link", { name: "Opened", exact: true }).first().click();
  await page.waitForURL(/#event\//);
  const failed = await page.getByText("This view failed").count();
  if (failed) throw new Error("hash event view crashed");
  await page.getByRole("heading", { name: "Opened" }).waitFor();
  await page.screenshot({ path: `${out}/explorer-hash-event.png`, fullPage: true });
  await page.waitForTimeout(400);

  await page.goto(`${base}/_triad/x/queries`);
  await page.getByRole("link", { name: "Balance", exact: true }).click();
  await page.waitForURL("**/_triad/x/queries/Balance");
  const idPicker = page.getByLabel("id", { exact: true });
  await idPicker.waitFor();
  const options = await idPicker.locator("option").allTextContents();
  if (!options.includes("acc-e2e")) throw new Error(`id picker has no acc-e2e: ${options.join(", ")}`);
  await idPicker.selectOption("acc-e2e");
  let balance = "";
  for (let attempt = 0; attempt < 20; attempt++) {
    await page.getByRole("button", { name: "Run" }).click();
    await page.waitForURL("**/_triad/x/queries/Balance?**");
    balance = await page.locator("body").innerText();
    if (balance.includes("balance_cents") && balance.includes("500")) break;
    await page.waitForTimeout(250);
  }
  if (!balance.includes("balance_cents") || !balance.includes("500")) {
    throw new Error("Balance run did not show 500");
  }
  await page.screenshot({ path: `${out}/explorer-query.png`, fullPage: true });
  await page.waitForTimeout(800);

  // A 401 from Run. bank-web's Balance has no authorize hook, so the browser answers the query
  // route with the problem+json that `QueryRoute::authorize` sends. tests/explore.rs checks that
  // the server sends it; this checks that the page shows it.
  const balanceRoute = "**/accounts/acc-e2e/balance*";
  await page.route(balanceRoute, (route) => route.fulfill({
    status: 401,
    contentType: "application/problem+json",
    body: JSON.stringify({ type: "about:blank", title: "Unauthorized", status: 401, code: "triad.unauthorized", detail: "sign in" }),
  }));
  await page.goto(`${base}/_triad#queries/Balance?id=acc-e2e`);
  const denied = page.getByRole("region", { name: "Result" });
  await denied.locator(".hc.bad", { hasText: /^401$/ }).waitFor();
  await denied.getByText("sign in").first().waitFor();
  await page.screenshot({ path: `${out}/explorer-query-401.png`, fullPage: true });
  await page.unroute(balanceRoute);

  // The gap line. A MemoryStore never leaves a hole, so the stream's real JSON gets the two fields
  // a Postgres store sets while an earlier position is still open (`Store::gap_wait`).
  const streamRoute = "**/_triad/streams/Account/acc-e2e*";
  await page.route(streamRoute, async (route) => {
    const response = await route.fetch();
    const body = { ...(await response.json()), waiting_at: 9, waiting_ms: 2500 };
    await route.fulfill({ response, json: body });
  });
  await page.goto(`${base}/_triad#stream/Account/acc-e2e`);
  await page.getByText("waiting at position 9 for 2.5s").waitFor();
  await page.screenshot({ path: `${out}/explorer-gap.png`, fullPage: true });
  await page.unroute(streamRoute);

  await page.goto(`${base}/_triad/x/log`);
  const deposited = page.locator("tr", { hasText: "Deposited" }).first();
  await deposited.getByRole("link", { name: "trace", exact: true }).click();
  await page.waitForURL("**/_triad/x/trace/**");
  await page.getByRole("link", { name: "Deposited", exact: true }).waitFor();
  await page.screenshot({ path: `${out}/explorer-log-trace.png`, fullPage: true });
  await page.waitForTimeout(800);

  if (errors.length) throw new Error(errors.join("\n"));
  console.log("explorer smoke ok: streams, query select and run, 401, gap line, log to trace");
} finally {
  const video = page.video();
  await context.close();
  await browser.close();
  if (video) {
    const saved = await video.path();
    const dest = `${out}/explorer.webm`;
    copyFileSync(saved, dest);
    console.log("video", dest);
  }
}
