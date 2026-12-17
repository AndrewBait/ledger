// Isolated browser contract tests. No demo data is read or modified.
import { chromium, expect } from "@playwright/test";
const base =
  "http://127.0.0.1:" +
  (process.env.LEDGER_UI_PORT === "8332" ? "8332" : "8310");
const browser = await chromium.launch({
  channel: process.env.CI ? "chromium" : "chrome",
});
try {
  const page = await browser.newPage({ viewport: { width: 375, height: 812 } });
  const requests = [];
  let ok = true;
  await page.route(base + "/ledger/health/ready", (r) =>
    r.fulfill({ status: 200 }),
  );
  await page.route(base + "/ledger/v1/**", (r) => {
    const request = r.request();
    const path = new URL(request.url()).pathname.split("/").at(-1);
    if (request.method() === "POST") {
      requests.push({
        key: request.headers()["idempotency-key"],
        body: request.postDataJSON(),
      });
      if (requests.length === 1) return r.abort();
      return r.fulfill({ json: { id: "transfer" } });
    }
    if (path === "accounts")
      return r.fulfill({
        json: [
          {
            id: "first-acct",
            name: "A",
            currency: "BRL",
            posted: Number.MAX_SAFE_INTEGER,
            available: Number.MAX_SAFE_INTEGER,
            reserved: 0,
          },
          {
            id: "second-acct",
            name: "B",
            currency: "BRL",
            posted: 0,
            available: 0,
            reserved: 0,
          },
          {
            id: "third-acct",
            name: "C",
            currency: "EUR",
            posted: 0,
            available: 0,
            reserved: 0,
          },
        ],
      });
    if (path === "reconciliation")
      return r.fulfill({
        json: { ok, pending_events: 0, issues: ok ? [] : [{ posted_diff: 1 }] },
      });
    return r.fulfill({ json: [] });
  });
  await page.goto(base + "/ledger/");
  await expect(
    page.getByText("BRL 90,071,992,547,409.91").first(),
  ).toBeVisible();
  await expect(page.locator("select[name=to] option")).toHaveCount(1);
  const submit = page.getByRole("button", { name: "Submit" });
  await page.getByLabel("Amount (BRL)").fill("0,01");
  await submit.click();
  await expect(page.getByText("Operation recorded.")).toBeVisible();
  expect(requests).toHaveLength(2);
  expect(requests[0]).toEqual(requests[1]);
  expect(requests[0].body.amount_minor).toBe(1);
  expect(requests[0].key).toBeTruthy();
  ok = false;
  await page.getByRole("button", { name: "Refresh" }).click();
  await expect(page.getByRole("alert")).toContainText("Writes are paused");
  await expect(submit).toBeDisabled();
  expect(
    await page.evaluate(() => document.body.scrollWidth <= window.innerWidth),
  ).toBeTruthy();
  console.log(
    "OK · mobile amounts, currency filter, idempotent network retry and reconciliation failure",
  );
} finally {
  await browser.close();
}
