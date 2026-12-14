import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Page, test as base } from "@playwright/test";

export const HISTORIES = fileURLToPath(new URL("../src/fixtures/histories", import.meta.url));
export const history = (name: string): Buffer => readFileSync(resolve(HISTORIES, name));

const ROOT = fileURLToPath(new URL("../test-results/files", import.meta.url));

/** A file of `mb` MB of spaces: over the cap, never parsed. */
export function oversized(mb = 51): string {
  const path = resolve(ROOT, `oversized-${mb}.jsonl`);
  if (!existsSync(path)) {
    mkdirSync(ROOT, { recursive: true });
    writeFileSync(path, Buffer.alloc(mb * 1024 * 1024, 0x20));
  }
  return path;
}

/** A valid history of about `mb` MB, slow enough to cancel. */
export function slowHistory(mb = 30): string {
  const path = resolve(ROOT, `slow-${mb}.jsonl`);
  if (!existsSync(path)) {
    const head = history("valid.jsonl").toString("utf8").split("\n")[0] ?? "";
    const line = '{"index":0,"process":0,"session":0,"type":"invoke","time":1,"txn":[{"f":"ap","tbl":0,"id":1,"tok":5}]}\n';
    mkdirSync(ROOT, { recursive: true });
    writeFileSync(path, head + "\n" + line.repeat(Math.floor((mb * 1024 * 1024) / line.length)));
  }
  return path;
}

export interface Watch {
  requests: string[];
  cspErrors: string[];
  pageErrors: string[];
  /** Requests that could carry data out (anything but GET). */
  uploads: string[];
}

/** A test that records every request and CSP violation and checks them after. */
export const test = base.extend<{ watch: Watch }>({
  watch: [
    async ({ page, baseURL }, use) => {
    const watch: Watch = { requests: [], cspErrors: [], pageErrors: [], uploads: [] };
    page.on("request", (r) => {
      watch.requests.push(r.url());
      if (r.method() !== "GET") watch.uploads.push(`${r.method()} ${r.url()}`);
    });
    page.on("console", (m) => {
      if (/Content Security Policy|Refused to/i.test(m.text())) watch.cspErrors.push(m.text());
    });
    page.on("pageerror", (e) => watch.pageErrors.push(e.message));
    await use(watch);
    const origin = new URL(baseURL ?? "http://127.0.0.1").origin;
    const foreign = watch.requests.filter((u) => !u.startsWith(origin) && !u.startsWith("data:") && !u.startsWith("blob:"));
    expect(foreign, "third-party requests").toEqual([]);
    expect(watch.cspErrors, "CSP violations").toEqual([]);
    expect(watch.pageErrors, "uncaught page errors").toEqual([]);
    expect(watch.uploads, "requests other than GET").toEqual([]);
    },
    { auto: true },
  ],
});

export { expect };

export function isNarrow(page: Page): boolean {
  return (page.viewportSize()?.width ?? 1440) < 880;
}

export async function openExplorer(page: Page): Promise<void> {
  await page.goto("/");
  await expect(page.locator(".ring-svg")).toBeVisible();
  await expect(page.locator(".step")).not.toHaveCount(0);
}

export async function selectView(page: Page, name: string): Promise<void> {
  await page.getByRole("tab", { name }).click();
}

/** Serve 404 for every data file (no generated data in the build). */
export async function noData(page: Page): Promise<void> {
  await page.route("**/data/**", (route) => route.fulfill({ status: 404, body: "" }));
}
