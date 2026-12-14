/** `POST /v1/txn`: routing, auth, rate limit, body cap, validation, quota, execution. */
import { authorize } from "./auth";
import { parseJson, readCapped } from "./body";
import { errorResponse, isJsonContentType, json, notFound } from "./http";
import { bodyLengthOk, MAX_BODY_BYTES } from "./limits";
import { buildPlan, finish, type Plan } from "./plan";
import type { Backend, ExecResult, TxnRequest } from "./types";
import { validateRequest } from "./validate";

/** Everything the handler needs from the environment; injected for tests. */
export interface Deps {
  secret: string | undefined;
  allow: ReadonlySet<string>;
  /** Take one rate-limit token for the given key; false when over the limit. */
  limit(key: string): Promise<boolean>;
  /**
   * Charge one transaction writing `rows` rows to the backend's daily
   * quota; false when over a cap. A rejection counts as false.
   */
  charge(backend: Backend, rows: number): Promise<boolean>;
  run(backend: Backend, plan: Plan, bookmark: string | null): Promise<ExecResult>;
}

/** The only isolation level D1 and SQLite Durable Objects provide. */
export const SUPPORTED_LEVEL = "serializable";

/** Route, authenticate and rate-limit; a response means stop. */
async function admit(req: Request, deps: Deps): Promise<Response | null> {
  if (req.method !== "POST" || new URL(req.url).pathname !== "/v1/txn") return notFound();
  const key = await authorize(req.headers.get("authorization"), deps.secret);
  if (key === null) return errorResponse("unauthorized");
  if (!(await deps.limit(key))) return errorResponse("rate-limited");
  if (!isJsonContentType(req.headers.get("content-type"))) return errorResponse("bad-request");
  const declared = req.headers.get("content-length");
  if (declared !== null && !bodyLengthOk(declared)) return errorResponse("too-large");
  return null;
}

async function readRequest(req: Request, deps: Deps): Promise<TxnRequest | Response> {
  const bytes = await readCapped(req.body, MAX_BODY_BYTES);
  if (bytes === null) return errorResponse("too-large");
  const parsed = validateRequest(parseJson(bytes), deps.allow);
  if (parsed === null) return errorResponse("bad-request");
  if (parsed.level !== SUPPORTED_LEVEL) return errorResponse("unsupported");
  return parsed;
}

/** Reserve the plan's cost; fails closed when the quota cannot be checked. */
async function admitted(req: TxnRequest, plan: Plan, deps: Deps): Promise<boolean> {
  try {
    return await deps.charge(req.backend, plan.rowsWritten);
  } catch {
    return false;
  }
}

async function execute(req: TxnRequest, deps: Deps): Promise<Response> {
  const plan = buildPlan(req);
  if (!(await admitted(req, plan, deps))) return errorResponse("quota-exhausted");
  const res = await deps.run(req.backend, plan, req.bookmark);
  if (!res.ok) return errorResponse(res.code);
  const txn = finish(req.txn, plan, res.rows);
  return json(200, { status: "ok", txn, error: null, bookmark: res.bookmark });
}

/** Handle one request. Unexpected failures become `internal` with no detail. */
export async function handle(req: Request, deps: Deps): Promise<Response> {
  try {
    const stop = await admit(req, deps);
    if (stop !== null) return stop;
    const parsed = await readRequest(req, deps);
    if (parsed instanceof Response) return parsed;
    return await execute(parsed, deps);
  } catch {
    return errorResponse("internal");
  }
}
