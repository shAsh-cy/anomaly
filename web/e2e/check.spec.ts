import { expect, history, oversized, slowHistory, test } from "./fixtures";

const input = (page: import("@playwright/test").Page) => page.locator('input[type="file"]');

test.beforeEach(async ({ page }) => {
  await page.goto("/#/check");
  await expect(page.getByText("Nothing leaves the browser.")).toBeVisible();
});

test("empty state before a file is chosen", async ({ page }) => {
  await expect(page.getByText("No file checked yet")).toBeVisible();
});

test("a valid history is checked in the browser", async ({ page, watch }) => {
  await input(page).setInputFiles({ name: "valid.jsonl", mimeType: "application/json", buffer: history("valid.jsonl") });
  await expect(page.locator('.own-status[data-state="no-anomalies"], .own-status[data-state="anomalies"]')).toBeVisible();
  await expect(page.locator("table.verdicts")).toBeVisible();
  // Nothing leaves the browser: no request other than GET of static files.
  expect(watch.uploads).toEqual([]);
});

test("a malformed history reports its line number", async ({ page }) => {
  await input(page).setInputFiles({ name: "bad.jsonl", mimeType: "application/json", buffer: history("malformed.jsonl") });
  await expect(page.getByText("This file is not a valid history")).toBeVisible();
  await expect(page.getByText(/bad\.jsonl, line 3:/)).toBeVisible();
});

test("an Elle history is recognised", async ({ page }) => {
  await input(page).setInputFiles({ name: "h.edn", mimeType: "text/plain", buffer: history("elle.edn") });
  await expect(page.getByText("Format not supported yet")).toBeVisible();
});

test("a file over the size cap is refused before reading", async ({ page }) => {
  await input(page).setInputFiles(oversized());
  await expect(page.getByText("File too large")).toBeVisible();
  await expect(page.getByText(/oversized-51\.jsonl is 51\.0 MB; the cap is 50\.0 MB/)).toBeVisible();
});

test("a running check can be cancelled", async ({ page }) => {
  await input(page).setInputFiles(slowHistory());
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByText("No file checked yet")).toBeVisible();
  await expect(page.getByText("Check cancelled")).toBeVisible();
  await input(page).setInputFiles({ name: "valid.jsonl", mimeType: "application/json", buffer: history("valid.jsonl") });
  await expect(page.locator("table.verdicts")).toBeVisible();
});

test("WASM unavailable when the module cannot load", async ({ page }) => {
  await page.route("**/*.wasm", (route) => route.fulfill({ status: 404, body: "" }));
  await page.goto("/#/explorer");
  await page.goto("/#/check");
  await page.reload();
  await expect(page.getByText("WASM unavailable")).toBeVisible();
});
