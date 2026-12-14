/** Fetch and validate optional data files from `data/`. */
import { type Check, validate } from "./guard";

export type Loaded<T> =
  | { status: "ok"; value: T }
  | { status: "missing" }
  | { status: "invalid"; error: string };

export type FetchLike = (url: string) => Promise<Response>;

/** Resolve a path inside `data/` against the app's base URL. */
export function dataUrl(path: string, base: string = import.meta.env.BASE_URL): string {
  const prefix = base.endsWith("/") ? base : `${base}/`;
  return `${prefix}data/${path}`;
}

/**
 * Load `data/<path>` and check it. A 404 or network failure is "missing";
 * anything that does not parse or match the shape is "invalid".
 */
export async function loadData<T>(
  path: string,
  check: Check<T>,
  fetchFn: FetchLike = (url) => fetch(url),
): Promise<Loaded<T>> {
  let response: Response;
  try {
    response = await fetchFn(dataUrl(path));
  } catch {
    return { status: "missing" };
  }
  if (response.status === 404) return { status: "missing" };
  // A static host that falls back to index.html for unknown paths.
  if ((response.headers.get("content-type") ?? "").includes("text/html")) {
    return { status: "missing" };
  }
  if (!response.ok) return { status: "invalid", error: `HTTP ${response.status}` };
  let body: unknown;
  try {
    body = await response.json();
  } catch {
    return { status: "invalid", error: `${path} is not valid JSON` };
  }
  const result = validate(check, body, path);
  return result.ok ? { status: "ok", value: result.value } : { status: "invalid", error: result.error };
}
