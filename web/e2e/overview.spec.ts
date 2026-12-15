/**
 * The whole-history overview strip above the detailed timeline: layout in
 * the hero, labels, keyboard brushing with a visible focus ring, and its
 * states (one session, thousands of sessions, no anomaly, empty, another
 * format). Runs in both themes at 1440x900, 1366x768 and 390x844; the
 * screenshots go to e2e/screenshots/<project>/ (git-ignored).
 */
import { fileURLToPath } from "node:url";
import type { Page, TestInfo } from "@playwright/test";
import { expect, history, isNarrow, openExplorer, test } from "./fixtures";

const HEADER = '{"v":2,"workload":"d","tables":["t"],"indexed":[],"target":"x","seed":1}';

/** A serial format-2 history: `n` read-only transactions over `sessions` sessions. */
function serial(n: number, sessions: number): Buffer {
  const lines = [HEADER];
  const txn = '[{"f":"r","tbl":0,"id":1,"out":null}]';
  for (let i = 0; i < n; i++) {
    const s = i % sessions;
    const t = 1000 * (i + 1);
    lines.push(`{"index":${2 * i},"process":${s},"session":${s},"type":"invoke","time":${t},"txn":${txn}}`);
    lines.push(`{"index":${2 * i + 1},"process":${s},"session":${s},"type":"ok","time":${t + 500},"txn":${txn}}`);
  }
  return Buffer.from(lines.join("\n") + "\n");
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await page.screenshot({
    path: fileURLToPath(new URL(`screenshots/${info.project.name}/${name}.png`, import.meta.url)),
    animations: "disabled",
  });
}

async function check(page: Page, name: string, buffer: Buffer): Promise<void> {
  await page.goto("/#/check");
  await page.locator('input[type="file"]').setInputFiles({ name, mimeType: "application/json", buffer });
  await expect(page.locator('.own-status[data-state="no-anomalies"]')).toBeVisible();
  await page.locator(".history-panel").scrollIntoViewIfNeeded();
}

test("the strip sits in the hero with labels, an anomaly marker and a brush", async ({ page }, info) => {
  await openExplorer(page);
  const strip = page.locator(".viewer .overview");
  await expect(strip).toHaveAttribute("data-state", "ready");
  await expect(strip.getByRole("heading", { name: "Whole history" })).toBeVisible();
  await expect(strip.locator(".overview-caption")).toHaveText("8 operations, 3 sessions, 2 anomaly transactions marked");
  await expect(strip.getByRole("img")).toHaveAttribute("aria-label", /Overview of 8 operations by session.*2 anomaly transactions marked/);
  const brush = strip.getByRole("slider", { name: "Timeline window" });
  await expect(brush).toHaveAttribute("aria-valuetext", /^from .* to .* of /);
  await expect(strip.getByText(/Anomaly transaction T2 at/)).toHaveCount(1);
  const vp = page.viewportSize();
  const box = await strip.boundingBox();
  const timeline = await page.locator(".viewer .timeline-canvas").boundingBox();
  if (vp === null || box === null || timeline === null) throw new Error("not laid out");
  expect(box.y + box.height).toBeLessThanOrEqual(timeline.y);
  if (!isNarrow(page)) expect(timeline.y + timeline.height).toBeLessThanOrEqual(vp.height);
  expect(box.x + box.width).toBeLessThanOrEqual(vp.width);
  await shot(page, info, "overview-hero");
});

test("keyboard brushing moves and resizes the window with a visible focus ring", async ({ page }, info) => {
  await openExplorer(page);
  const brush = page.getByRole("slider", { name: "Timeline window" });
  await expect(brush).toBeVisible();
  let focused = false;
  for (let i = 0; i < 60 && !focused; i++) {
    await page.keyboard.press("Tab");
    focused = await brush.evaluate((el) => el === document.activeElement);
  }
  expect(focused).toBe(true);
  const outline = await brush.evaluate((el) => getComputedStyle(el).outlineStyle);
  expect(outline).not.toBe("none");
  await page.getByRole("button", { name: "Show all" }).click();
  await brush.focus();
  const full = await brush.getAttribute("aria-valuetext");
  await page.keyboard.press("Shift+ArrowLeft");
  const narrower = await brush.getAttribute("aria-valuetext");
  expect(narrower).not.toBe(full);
  await page.keyboard.press("ArrowRight");
  await expect(brush).not.toHaveAttribute("aria-valuetext", narrower ?? "");
  await expect(page.locator(".timeline-caption")).toHaveText(/^\+\d.* to \+.*: \d+ transactions$/);
  await page.keyboard.press("Home");
  await expect(brush).toHaveAttribute("aria-valuetext", /^from 0 to /);
  await shot(page, info, "overview-keyboard");
});

test("dragging on the strip sets the detailed timeline's window", async ({ page }) => {
  await openExplorer(page);
  const plot = page.locator(".viewer .overview-plot");
  await page.getByRole("button", { name: "Show all" }).click();
  await plot.scrollIntoViewIfNeeded();
  const box = await plot.boundingBox();
  if (box === null) throw new Error("no plot");
  const before = await page.locator(".timeline-caption").textContent();
  await page.mouse.move(box.x + 100, box.y + 30);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, box.y + 30, { steps: 5 });
  await page.mouse.up();
  await expect(page.locator(".timeline-caption")).not.toHaveText(before ?? "");
  await expect(page.getByRole("slider", { name: "Timeline window" })).toHaveAttribute("aria-valuetext", /^from \+/);
});

test("one session: the lane is labelled and no anomaly is marked", async ({ page }, info) => {
  await check(page, "one-session.jsonl", serial(40, 1));
  const strip = page.locator(".history-panel .overview");
  await expect(strip).toHaveAttribute("data-state", "ready");
  await expect(strip.locator(".overview-caption")).toHaveText("80 operations, 1 session, no anomaly to mark");
  await expect(page.locator(".history-panel .timeline-caption")).toHaveText(/40 transactions$/);
  await shot(page, info, "overview-one-session");
});

test("thousands of sessions are collapsed into rows with a count", async ({ page }, info) => {
  await check(page, "sessions.jsonl", serial(4000, 4000));
  const strip = page.locator(".history-panel .overview");
  await expect(strip.locator(".overview-caption")).toHaveText("8,000 operations, 4,000 sessions, no anomaly to mark");
  // 4,000 transactions exceed the detailed timeline's cap: it aggregates and says so.
  await expect(page.locator(".history-panel .timeline")).toHaveAttribute("data-window", "aggregated");
  await expect(page.locator(".history-panel .timeline-caption")).toHaveText(/narrow the window/);
  await shot(page, info, "overview-many-sessions");
});

test("empty history and another format", async ({ page }, info) => {
  await check(page, "empty.jsonl", Buffer.from(HEADER + "\n"));
  await expect(page.locator(".history-panel .overview")).toHaveAttribute("data-state", "empty");
  await expect(page.getByText("This history has no operations.")).toBeVisible();
  await shot(page, info, "overview-empty");
  await check(page, "h.edn", history("elle.edn"));
  await expect(page.getByText("The overview reads Anomaly JSONL histories only")).toBeVisible();
});

test("the explorer's scenario without anomalies shows its history", async ({ page }) => {
  await openExplorer(page);
  await page.getByRole("button", { name: /no anomalies/ }).click();
  await expect(page.locator(".stage-empty .overview")).toHaveAttribute("data-state", "ready");
  await expect(page.locator(".stage-empty .overview-caption")).toHaveText(/no anomaly to mark$/);
});
