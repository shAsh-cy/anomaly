/**
 * Screenshots of every view against the generated data in web/public/data/
 * (not the fixtures), written to e2e/screenshots/<project>/real-*.png
 * (git-ignored). Assertions only check that each state was reached.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page, TestInfo } from "@playwright/test";
import { expect, history, test } from "./fixtures";

const DATA = fileURLToPath(new URL("../public/data", import.meta.url));
const FILES = fileURLToPath(new URL("../test-results/files", import.meta.url));

interface IndexEntry {
  id: string;
  title: string;
  file: string;
}

function scenarios(): IndexEntry[] {
  const idx = JSON.parse(readFileSync(resolve(DATA, "scenarios/index.json"), "utf8")) as { scenarios: IndexEntry[] };
  return idx.scenarios;
}

/** The history of a generated scenario, written out as a JSONL file. */
function scenarioHistory(file: string): string {
  const path = resolve(FILES, `real-${file.replace(/\.json$/, ".jsonl")}`);
  if (!existsSync(path)) {
    const sc = JSON.parse(readFileSync(resolve(DATA, "scenarios", file), "utf8")) as { history: string };
    mkdirSync(FILES, { recursive: true });
    writeFileSync(path, sc.history);
  }
  return path;
}

/** Serve /data/* from web/public/data instead of the fixtures. */
async function realData(page: Page): Promise<void> {
  await page.route("**/data/**", async (route) => {
    const rel = decodeURIComponent(new URL(route.request().url()).pathname.replace(/^.*?\/data\//, ""));
    const file = resolve(DATA, rel);
    if (!file.startsWith(DATA) || !existsSync(file)) {
      await route.fulfill({ status: 404, body: "" });
      return;
    }
    await route.fulfill({ status: 200, contentType: "application/json", body: readFileSync(file) });
  });
}

/** The page must not scroll sideways; names the widest offender if it does. */
async function noOverflow(page: Page, name: string): Promise<void> {
  const res = await page.evaluate(() => {
    const vw = document.documentElement.clientWidth;
    if (document.documentElement.scrollWidth <= vw) return null;
    let worst = "";
    let right = vw;
    for (const el of Array.from(document.querySelectorAll("body *"))) {
      const r = el.getBoundingClientRect();
      if (r.right > right + 1) {
        right = r.right;
        worst = `${el.tagName.toLowerCase()}.${(el as HTMLElement).className}`;
      }
    }
    return `${worst} reaches ${Math.round(right)} px of ${vw}`;
  });
  expect(res, `horizontal overflow in ${name}`).toBeNull();
}

async function shot(page: Page, info: TestInfo, name: string): Promise<void> {
  await noOverflow(page, name);
  await page.screenshot({
    path: fileURLToPath(new URL(`screenshots/${info.project.name}/real-${name}.png`, import.meta.url)),
    fullPage: true,
    animations: "disabled",
  });
}

test("real data: every curated scenario in the explorer", async ({ page }, info) => {
  test.setTimeout(90_000);
  await realData(page);
  await page.goto("/");
  await expect(page.locator(".picker-item")).not.toHaveCount(0);
  for (const s of scenarios()) {
    await page.locator(".picker-item", { hasText: s.title }).click();
    await expect(page.locator(".scenario-title").first()).toHaveText(s.title);
    await page.waitForTimeout(150);
    await shot(page, info, `explorer-${s.id}`);
  }
});

test("real data: narration step and ribbon", async ({ page }, info) => {
  await realData(page);
  await page.goto("/");
  await expect(page.locator(".step")).not.toHaveCount(0);
  const steps = await page.locator(".step-button").count();
  await page.locator(".step-button").nth(steps - 1).click();
  await shot(page, info, "explorer-narration-last-step");
  await page.goto("/#/ribbon");
  await page.waitForTimeout(300);
  await shot(page, info, "ribbon");
});

test("real data: matrix and evidence", async ({ page }, info) => {
  await realData(page);
  await page.goto("/#/matrix");
  await expect(page.locator("table.matrix")).toBeVisible();
  await shot(page, info, "matrix");
  await page.goto("/#/evidence");
  await expect(page.locator(".evidence-card")).toHaveCount(5);
  const elle = JSON.parse(readFileSync(resolve(DATA, "elle.json"), "utf8")) as { rows: unknown[] };
  if (elle.rows.length === 0) {
    await expect(page.locator(".evidence-card", { hasText: "Agreement with Elle" }).getByText("Not run", { exact: true })).toBeVisible();
  }
  await page.waitForTimeout(300);
  await shot(page, info, "evidence");
});

test("real data: check your own with an anomaly and with Elle", async ({ page }, info) => {
  await realData(page);
  const input = page.locator('input[type="file"]');
  await page.goto("/#/check");
  await input.setInputFiles(scenarioHistory("lost-update.json"));
  await expect(page.locator("table.verdicts")).toBeVisible();
  await shot(page, info, "check-anomaly");
  await input.setInputFiles(scenarioHistory("pg-rr-phantom-write-skew.json"));
  await expect(page.locator("table.verdicts")).toBeVisible();
  await shot(page, info, "check-pg-phantom");
  await input.setInputFiles({ name: "h.edn", mimeType: "text/plain", buffer: history("elle.edn") });
  await expect(page.locator("table.verdicts")).toBeVisible();
  await shot(page, info, "check-elle");
  await page.keyboard.press("Tab");
  await page.goto("/");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await shot(page, info, "focus-tab");
});
