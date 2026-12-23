/** Helpers shared by the browser performance run (`perf.bench.ts`). */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import type { Page } from "@playwright/test";

export const WEB = fileURLToPath(new URL("..", import.meta.url));
export const ROOT = resolve(WEB, "..");
export const RUNS = 5;

export function env(name: string): string {
  const v = process.env[name];
  if (v === undefined || v === "") throw new Error(`${name} is not set; run scripts/gate/bench-ui.sh`);
  return v;
}

export interface Stats {
  median: number;
  min: number;
  max: number;
  n: number;
}

/** Lower median, min and max, as `anomaly bench` reports them. */
export function stats(xs: readonly number[]): Stats | null {
  const s = [...xs].sort((p, q) => p - q);
  const lo = s[0];
  const hi = s.at(-1);
  const med = s[Math.floor((s.length - 1) / 2)];
  if (lo === undefined || hi === undefined || med === undefined) return null;
  return { median: med, min: lo, max: hi, n: s.length };
}

export function loadAverage(): string {
  return readFileSync("/proc/loadavg", "utf8").split(" ").slice(0, 3).join(" ");
}

/** First line of an error, without terminal colour codes. */
export function message(e: unknown): string {
  const text = e instanceof Error ? e.message : String(e);
  return (text.replace(/\u001b\[[0-9;]*m/g, "").split("\n")[0] ?? "").trim();
}

/** The largest committed `.jsonl` history under evidence/. */
export function largestEvidenceHistory(): string {
  const files: string[] = [];
  const walk = (dir: string): void => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (name.endsWith(".jsonl")) files.push(p);
    }
  };
  walk(join(ROOT, "evidence"));
  const sorted = files.sort((p, q) => statSync(q).size - statSync(p).size || p.localeCompare(q));
  const first = sorted[0];
  if (first === undefined) throw new Error("no .jsonl history under evidence/");
  return first;
}

export function opCount(text: string): number {
  return text.split("\n").filter((l) => l.trim() !== "").length - 1;
}

export function sizes(file: string): { raw_bytes: number; gzip_bytes: number; brotli_bytes: number } {
  const data = readFileSync(file);
  return {
    raw_bytes: data.length,
    gzip_bytes: gzipSync(data, { level: 9 }).length,
    brotli_bytes: brotliCompressSync(data, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } }).length,
  };
}

/** A numeric data attribute, or null. */
export async function num(page: Page, selector: string, attr: string): Promise<number | null> {
  const v = await page.locator(selector).first().getAttribute(attr);
  return v === null || v === "" ? null : Number(v);
}
