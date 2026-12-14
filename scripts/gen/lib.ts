// Shared helpers for the data generators. The generators read the raw
// evidence JSON written by committed `anomaly` commands and write the
// docs and UI data files. They never compute a number that is not in, or
// arithmetically derived from, an evidence file.
import { mkdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** Repository root. */
export const ROOT: string = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

/** A JSON value. */
export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };
/** A JSON object. */
export type Obj = { [k: string]: Json };

/** Path under the repository root. */
export function rel(...parts: string[]): string {
  return join(ROOT, ...parts);
}

/** Whether a repository file exists. */
export function exists(path: string): boolean {
  return existsSync(path);
}

/** Read a JSON object, or null when the file is missing. */
export function readObj(path: string): Obj | null {
  if (!existsSync(path)) return null;
  const v: unknown = JSON.parse(readFileSync(path, "utf8"));
  if (typeof v !== "object" || v === null || Array.isArray(v)) {
    throw new Error(`${path}: expected a JSON object`);
  }
  return v as Obj;
}

/** Write pretty JSON with a trailing newline, creating directories. */
export function writeJson(path: string, value: Json): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, JSON.stringify(value, null, 2) + "\n");
}

/** Write text, creating directories. */
export function writeText(path: string, text: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** Run time: `SOURCE_DATE_EPOCH` when set, so reruns can be byte-identical. */
export function generatedAt(): string {
  const e = process.env["SOURCE_DATE_EPOCH"];
  const d = e === undefined ? new Date() : new Date(Number(e) * 1000);
  return d.toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** Field of an object as an object (empty when absent). */
export function o(v: Json | undefined): Obj {
  return typeof v === "object" && v !== null && !Array.isArray(v) ? v : {};
}

/** Field as an array (empty when absent). */
export function a(v: Json | undefined): Json[] {
  return Array.isArray(v) ? v : [];
}

/** Field as a number, or null. */
export function n(v: Json | undefined): number | null {
  return typeof v === "number" ? v : null;
}

/** Field as a string (empty when absent). */
export function s(v: Json | undefined): string {
  return typeof v === "string" ? v : "";
}

/** Percentage text with one decimal, from a count and a total. */
export function pct(num: number, den: number): string {
  if (den === 0) return "n/a";
  return `${((100 * num) / den).toFixed(1)}%`;
}

/** Markdown table. */
export function table(head: string[], rows: string[][]): string {
  const line = (r: string[]): string => `| ${r.join(" | ")} |`;
  return [line(head), line(head.map(() => "---")), ...rows.map(line)].join("\n") + "\n";
}
