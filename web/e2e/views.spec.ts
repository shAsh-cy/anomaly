import { expect, noData, selectView, test } from "./fixtures";

test("matrix renders and hosted targets read not run", async ({ page }) => {
  await page.goto("/#/matrix");
  const table = page.locator("table.matrix");
  await expect(table).toBeVisible();
  const hostedCol = await table.locator("thead th").evaluateAll((ths) =>
    ths.findIndex((th) => th.textContent.includes("hosted X")),
  );
  expect(hostedCol).toBeGreaterThan(0);
  const cells = await table.locator("tbody tr").evaluateAll(
    (rows, col) => rows.map((r) => r.children[col]?.textContent.trim() ?? ""),
    hostedCol,
  );
  expect(cells.every((c) => c === "not run")).toBe(true);
  await page.getByRole("button", { name: "partition" }).click();
  await expect(table.getByText("n/a")).toBeVisible();
});

test("evidence strip shows each generated file with its source", async ({ page }) => {
  await page.goto("/");
  await selectView(page, "Evidence");
  await expect(page.locator(".evidence-card")).toHaveCount(5);
  await expect(page.locator(".provenance")).toHaveCount(5);
  await expect(page.getByText("fixture machine")).toBeVisible();
});

test("matrix and evidence show not run without data", async ({ page }) => {
  await noData(page);
  await page.goto("/#/matrix");
  await expect(page.getByText("Matrix: not run")).toBeVisible();
  await page.goto("/#/evidence");
  await expect(page.getByText("Not run", { exact: true })).toHaveCount(5);
});

test("views are reachable with the keyboard through the tab list", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("tab", { name: "Explorer" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("tab", { name: "Predicate ribbon" })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("End");
  await expect(page.getByRole("tab", { name: "Check your own" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByText("Nothing leaves the browser.")).toBeVisible();
  expect(page.url()).toContain("#/check");
});
