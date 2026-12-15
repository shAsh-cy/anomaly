import { expect, isNarrow, noData, openExplorer, test } from "./fixtures";

test("hero is visible without scrolling, or stacks a compact picker then the ring when narrow", async ({ page }) => {
  await openExplorer(page);
  const vp = page.viewportSize();
  if (vp === null) throw new Error("no viewport");
  const ring = await page.locator(".viewer-ring").boundingBox();
  const timeline = await page.locator(".viewer-timeline").boundingBox();
  const narration = await page.locator(".viewer-narration").boundingBox();
  const picker = await page.locator(".picker").boundingBox();
  if (ring === null || timeline === null || narration === null || picker === null) throw new Error("hero missing");
  if (isNarrow(page)) {
    expect(ring.y).toBeLessThan(timeline.y);
    expect(timeline.y).toBeLessThan(narration.y);
    // A one-row scenario picker sits above the ring and leaves it in the top half of the screen.
    expect(picker.y).toBeLessThan(ring.y);
    expect(picker.height).toBeLessThan(160);
    expect(ring.y).toBeLessThan(vp.height / 2);
    expect(ring.width).toBeLessThanOrEqual(vp.width);
    const svg = await page.locator(".ring-svg").boundingBox();
    expect(svg?.height ?? 0).toBeGreaterThan(150);
  } else {
    for (const box of [ring, timeline, narration]) {
      expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.y + box.height).toBeLessThanOrEqual(vp.height);
      expect(box.x + box.width).toBeLessThanOrEqual(vp.width);
    }
    const scroll = await page.evaluate(() => document.documentElement.scrollHeight - window.innerHeight);
    expect(scroll).toBeLessThanOrEqual(0);
    const svg = await page.locator(".ring-svg").boundingBox();
    expect(svg?.height ?? 0).toBeGreaterThan(280);
  }
});

test("every edge has a text label and the legend names each family", async ({ page }) => {
  await openExplorer(page);
  const labels = await page.locator(".edge-label").allTextContents();
  expect(labels).toEqual(["rw predicate", "wr item"]);
  await expect(page.locator(".legend-item")).toHaveText(["ww", "wr", "rw", "order"].map((t) => new RegExp(`^${t}`)));
  for (const edge of await page.locator(".ring-edge").all()) {
    await expect(edge).toHaveAttribute("aria-label", /T\d+ (ww|wr|rw|realtime|process|session) T\d+/);
  }
});

test("one edge is selected by default and narration renders the proof", async ({ page }) => {
  await openExplorer(page);
  await expect(page.locator('.ring-edge[aria-pressed="true"]')).toHaveCount(1);
  await expect(page.locator('.step-button[aria-pressed="true"]')).toHaveCount(1);
  await expect(page.locator(".step").first()).toContainText(
    "Row 7 versions [absent, 11, 12] do not match and [13] does, so T2 read absent, 11 or 12 and precedes T3, which wrote 13.",
  );
});

test("arrow keys move the selection across ring, timeline and narration", async ({ page }) => {
  await openExplorer(page);
  const first = page.locator('[data-edge="0"]');
  await first.focus();
  await expect(first).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator('[data-edge="1"]')).toBeFocused();
  await expect(page.locator('[data-edge="1"]')).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator('[data-step="1"]')).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".timeline-canvas canvas")).toHaveAttribute("aria-label", /highlighted: T3 and T2/);
  await page.locator('[data-step="1"]').focus();
  await page.keyboard.press("ArrowDown");
  await expect(page.locator('[data-step="0"]')).toBeFocused();
  await expect(page.locator('[data-edge="0"]')).toHaveAttribute("aria-pressed", "true");
});

test("tab order reaches the selected edge with a visible focus ring", async ({ page }) => {
  await openExplorer(page);
  let found = false;
  for (let i = 0; i < 40 && !found; i++) {
    await page.keyboard.press("Tab");
    found = await page.evaluate(() => document.activeElement?.getAttribute("data-edge") === "0");
  }
  expect(found).toBe(true);
  const stroke = await page.locator('[data-edge="0"] .edge-label-bg').evaluate((el) => getComputedStyle(el).strokeWidth);
  expect(parseFloat(stroke)).toBeGreaterThanOrEqual(4);
});

test("scenario picker switches scenarios", async ({ page }) => {
  await openExplorer(page);
  await page.getByRole("button", { name: /predicate write skew/ }).click();
  await expect(page.locator(".scenario-title")).toHaveText("Fixture: predicate write skew");
  await expect(page.locator(".edge-label")).toHaveText(["rw predicate", "rw predicate"]);
  await page.getByRole("button", { name: /cycle through real time/ }).click();
  await expect(page.locator(".edge-label")).toHaveText(["ww item", "wr item", "realtime"]);
  await page.getByRole("button", { name: /no anomalies/ }).click();
  await expect(page.getByText("The checker found no anomalies in this history")).toBeVisible();
});

test("predicate ribbon shows versions, matches, interval and bound", async ({ page }) => {
  await openExplorer(page);
  await page.getByRole("link", { name: "Open in predicate ribbon" }).click();
  await expect(page.getByRole("heading", { name: /Predicate ribbon: T2 rw T3, row 7/ })).toBeVisible();
  const table = page.locator(".ribbon-table");
  await expect(table.locator("thead th")).toHaveText(["Version", "absent", "11", "12", "13"]);
  await expect(table.locator(".ribbon-match")).toHaveText(["does not match", "does not match", "does not match", "matches"]);
  await expect(table.locator(".ribbon-interval.is-in")).toHaveCount(3);
  await expect(table.getByText("H4-hi")).toBeVisible();
});

test("theme toggle switches and persists", async ({ page }) => {
  await openExplorer(page);
  const before = await page.evaluate(() => document.documentElement.dataset.theme);
  await page.locator(".theme-toggle").click();
  const after = await page.evaluate(() => document.documentElement.dataset.theme);
  expect(after).not.toBe(before);
  await page.reload();
  await expect(page.locator(".ring-svg")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.dataset.theme)).toBe(after);
});

test("explorer and ribbon empty states without data", async ({ page }) => {
  await noData(page);
  await page.goto("/");
  await expect(page.getByText("No scenarios in this build")).toBeVisible();
  await page.goto("/#/ribbon");
  await expect(page.getByText("No scenario selected")).toBeVisible();
});

test("invalid scenario index shows an error", async ({ page }) => {
  await page.route("**/data/scenarios/index.json", (route) =>
    route.fulfill({ status: 200, contentType: "application/json", body: '{"v":1}' }),
  );
  await page.goto("/");
  await expect(page.getByText("The scenario index is not valid")).toBeVisible();
});
