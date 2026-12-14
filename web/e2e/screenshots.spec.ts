/**
 * Screenshots of every view and state for the review round, written to
 * e2e/screenshots/<project>/ (git-ignored). Assertions only check that each
 * state was reached.
 */
import { fileURLToPath } from "node:url";
import type { Page, TestInfo } from "@playwright/test";
import { expect, history, noData, openExplorer, oversized, slowHistory, test } from "./fixtures";

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await page.screenshot({
    path: fileURLToPath(new URL(`screenshots/${info.project.name}/${name}.png`, import.meta.url)),
    fullPage: true,
    animations: "disabled",
  });
}

test("screenshots: explorer, ribbon, matrix, evidence with data", async ({ page }, info) => {
  await openExplorer(page);
  await shot(page, info, "explorer-default");
  await page.locator('[data-edge="1"]').click();
  await shot(page, info, "explorer-edge-2");
  await page.getByRole("button", { name: /predicate write skew/ }).click();
  await expect(page.locator(".scenario-title")).toHaveText(/write skew/);
  await shot(page, info, "explorer-write-skew");
  await page.getByRole("button", { name: /cycle through real time/ }).click();
  await expect(page.locator(".edge-label")).toHaveCount(3);
  await shot(page, info, "explorer-realtime");
  await page.getByRole("button", { name: /no anomalies/ }).click();
  await expect(page.getByText("The checker found no anomalies in this history")).toBeVisible();
  await shot(page, info, "explorer-no-anomalies");
  await page.getByRole("button", { name: /misses a row/ }).click();
  await page.getByRole("link", { name: "Open in predicate ribbon" }).click();
  await expect(page.locator(".ribbon-table")).toBeVisible();
  await shot(page, info, "ribbon");
  await page.goto("/#/matrix");
  await expect(page.locator("table.matrix")).toBeVisible();
  await shot(page, info, "matrix");
  await page.goto("/#/evidence");
  await expect(page.locator(".provenance")).toHaveCount(5);
  await shot(page, info, "evidence");
});

test("screenshots: empty and error states", async ({ page }, info) => {
  await noData(page);
  await page.goto("/");
  await expect(page.getByText("No scenarios in this build")).toBeVisible();
  await shot(page, info, "explorer-no-data");
  await page.goto("/#/ribbon");
  await expect(page.getByText("No scenario selected")).toBeVisible();
  await shot(page, info, "ribbon-no-data");
  await page.goto("/#/matrix");
  await expect(page.getByText("Matrix: not run")).toBeVisible();
  await shot(page, info, "matrix-no-data");
  await page.goto("/#/evidence");
  await expect(page.getByText("Not run", { exact: true })).toHaveCount(5);
  await shot(page, info, "evidence-no-data");
  await page.unrouteAll();
  await page.route("**/data/scenarios/index.json", (r) => r.fulfill({ status: 200, contentType: "application/json", body: "{}" }));
  await page.goto("/#/explorer");
  await page.reload();
  await expect(page.getByText("The scenario index is not valid")).toBeVisible();
  await shot(page, info, "explorer-invalid-data");
});

test("screenshots: check your own states", async ({ page }, info) => {
  const input = page.locator('input[type="file"]');
  await page.goto("/#/check");
  await expect(page.getByText("No file checked yet")).toBeVisible();
  await shot(page, info, "check-empty");
  await input.setInputFiles({ name: "valid.jsonl", mimeType: "application/json", buffer: history("valid.jsonl") });
  await expect(page.locator("table.verdicts")).toBeVisible();
  await shot(page, info, "check-result");
  await input.setInputFiles({ name: "bad.jsonl", mimeType: "application/json", buffer: history("malformed.jsonl") });
  await expect(page.getByText("This file is not a valid history")).toBeVisible();
  await shot(page, info, "check-malformed");
  await input.setInputFiles({ name: "h.edn", mimeType: "text/plain", buffer: history("elle.edn") });
  await expect(page.getByText("Format not supported yet")).toBeVisible();
  await shot(page, info, "check-unsupported");
  await input.setInputFiles(oversized());
  await expect(page.getByText("File too large")).toBeVisible();
  await shot(page, info, "check-too-large");
  await input.setInputFiles(slowHistory());
  await expect(page.locator(".progress-block")).toBeVisible();
  await shot(page, info, "check-progress");
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByText("Check cancelled")).toBeVisible();
  await shot(page, info, "check-cancelled");
  await page.route("**/*.wasm", (r) => r.fulfill({ status: 404, body: "" }));
  await page.reload();
  await expect(page.getByText("WASM unavailable")).toBeVisible();
  await shot(page, info, "check-wasm-unavailable");
});
