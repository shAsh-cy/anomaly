/** Response construction. No CORS headers are ever set. */
import { errorBody, HTTP_STATUS } from "./errors";
import type { ErrorCode, TxnResponse } from "./types";

const JSON_HEADERS = { "content-type": "application/json", "cache-control": "no-store" };

/** A JSON response. */
export function json(status: number, body: TxnResponse): Response {
  return new Response(JSON.stringify(body), { status, headers: JSON_HEADERS });
}

/** A short-code error response. */
export function errorResponse(code: ErrorCode): Response {
  return json(HTTP_STATUS[code], errorBody(code));
}

/** 404 with an empty body for every other method or path. */
export function notFound(): Response {
  return new Response(null, { status: 404 });
}

/** Whether a Content-Type header names JSON (parameters such as charset are allowed). */
export function isJsonContentType(h: string | null): boolean {
  if (h === null) return false;
  const media = h.split(";")[0] ?? "";
  return media.trim().toLowerCase() === "application/json";
}
