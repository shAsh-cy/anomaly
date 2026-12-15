/**
 * Small hand-written runtime checks for untrusted JSON. Each check narrows
 * `unknown` to a type or throws a `ValidationError` naming the JSON path.
 */

export class ValidationError extends Error {
  readonly path: string;
  constructor(path: string, message: string) {
    super(`${path}: ${message}`);
    this.name = "ValidationError";
    this.path = path;
  }
}

export type Check<T> = (value: unknown, path: string) => T;

export type Validated<T> = { ok: true; value: T } | { ok: false; error: string };

/** Run a check and capture its failure as a value. */
export function validate<T>(check: Check<T>, value: unknown, root = "$"): Validated<T> {
  try {
    return { ok: true, value: check(value, root) };
  } catch (e) {
    if (e instanceof ValidationError) return { ok: false, error: e.message };
    throw e;
  }
}

function describe(value: unknown): string {
  if (value === null) return "null";
  if (Array.isArray(value)) return "an array";
  return typeof value === "object" ? "an object" : `a ${typeof value}`;
}

export const num: Check<number> = (v, path) => {
  if (typeof v !== "number" || !Number.isFinite(v)) {
    throw new ValidationError(path, `expected a number, got ${describe(v)}`);
  }
  return v;
};

export const int: Check<number> = (v, path) => {
  const n = num(v, path);
  if (!Number.isInteger(n)) throw new ValidationError(path, "expected an integer");
  return n;
};

export const nonNegInt: Check<number> = (v, path) => {
  const n = int(v, path);
  if (n < 0) throw new ValidationError(path, "expected a non-negative integer");
  return n;
};

export const str: Check<string> = (v, path) => {
  if (typeof v !== "string") {
    throw new ValidationError(path, `expected a string, got ${describe(v)}`);
  }
  return v;
};

export const bool: Check<boolean> = (v, path) => {
  if (typeof v !== "boolean") {
    throw new ValidationError(path, `expected a boolean, got ${describe(v)}`);
  }
  return v;
};

export function literal<const T extends string | number>(...values: readonly T[]): Check<T> {
  return (v, path) => {
    for (const candidate of values) {
      if (v === candidate) return candidate;
    }
    throw new ValidationError(path, `expected one of ${values.map(String).join(", ")}`);
  };
}

/**
 * `literal` for a closed set generated from the Rust types: the call does
 * not compile unless the values list every member of T, so a variant added
 * in Rust cannot be rejected at run time by a stale list.
 */
export function allOf<T extends string>() {
  return <const L extends readonly T[]>(
    ...values: L & ([T] extends [L[number]] ? unknown : { missing: Exclude<T, L[number]> })
  ): Check<T> => literal<T>(...values);
}

export function nullable<T>(check: Check<T>): Check<T | null> {
  return (v, path) => (v === null ? null : check(v, path));
}

export function optional<T>(check: Check<T>): Check<T | undefined> {
  return (v, path) => (v === undefined ? undefined : check(v, path));
}

export function arr<T>(check: Check<T>): Check<T[]> {
  return (v, path) => {
    if (!Array.isArray(v)) throw new ValidationError(path, `expected an array, got ${describe(v)}`);
    const items: unknown[] = v;
    return items.map((item, i) => check(item, `${path}[${i}]`));
  };
}

export function tuple2<A, B>(a: Check<A>, b: Check<B>): Check<[A, B]> {
  return (v, path) => {
    if (!Array.isArray(v) || v.length !== 2) {
      throw new ValidationError(path, "expected a pair");
    }
    const items: unknown[] = v;
    return [a(items[0], `${path}[0]`), b(items[1], `${path}[1]`)];
  };
}

/** Narrow to a plain object (not null, not an array). */
export function record(v: unknown, path: string): Record<string, unknown> {
  if (typeof v !== "object" || v === null || Array.isArray(v)) {
    throw new ValidationError(path, `expected an object, got ${describe(v)}`);
  }
  // A non-null, non-array object is indexable by string keys.
  return v as Record<string, unknown>;
}

type Shape = Record<string, Check<unknown>>;
type FromShape<S extends Shape> = { [K in keyof S]: ReturnType<S[K]> };

/** Check an object field by field. Unknown fields are ignored. */
export function obj<S extends Shape>(shape: S): Check<FromShape<S>> {
  return (v, path) => {
    const input = record(v, path);
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(shape)) {
      const check = shape[key];
      if (check === undefined) continue;
      const value = check(input[key], `${path}.${key}`);
      if (value !== undefined) out[key] = value;
    }
    // Every key of `shape` was checked above, so `out` has the shape's type.
    return out as FromShape<S>;
  };
}

/** Check a string-keyed map whose values share one check. */
export function dict<T>(check: Check<T>): Check<Record<string, T>> {
  return (v, path) => {
    const input = record(v, path);
    const out: Record<string, T> = {};
    for (const [key, value] of Object.entries(input)) {
      out[key] = check(value, `${path}.${key}`);
    }
    return out;
  };
}

/** Check a union discriminated by the string field `tag`. */
export function tagged<T>(tag: string, variants: Record<string, Check<T>>): Check<T> {
  return (v, path) => {
    const input = record(v, path);
    const key = input[tag];
    if (typeof key !== "string") {
      throw new ValidationError(`${path}.${tag}`, "expected a string tag");
    }
    const check = variants[key];
    if (check === undefined) {
      throw new ValidationError(`${path}.${tag}`, `unknown variant ${JSON.stringify(key)}`);
    }
    return check(v, path);
  };
}
