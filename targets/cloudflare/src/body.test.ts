import { describe, expect, it } from "vitest";
import { parseJson, readCapped } from "./body";

function stream(chunks: Uint8Array[]): ReadableStream<Uint8Array> {
  return new ReadableStream({
    start(c) {
      for (const ch of chunks) c.enqueue(ch);
      c.close();
    },
  });
}

describe("readCapped", () => {
  it("reads all chunks within the cap", async () => {
    const out = await readCapped(stream([new Uint8Array([1, 2]), new Uint8Array([3])]), 3);
    expect(Array.from(out ?? [])).toEqual([1, 2, 3]);
  });
  it("stops once the bytes read exceed the cap", async () => {
    expect(await readCapped(stream([new Uint8Array(3), new Uint8Array(2)]), 4)).toBeNull();
  });
  it("treats a missing body as empty", async () => {
    expect(await readCapped(null, 4)).toEqual(new Uint8Array(0));
  });
});

describe("parseJson", () => {
  it("parses UTF-8 JSON and rejects invalid input", () => {
    expect(parseJson(new TextEncoder().encode('{"a":1}'))).toEqual({ a: 1 });
    expect(parseJson(new TextEncoder().encode("{"))).toBeUndefined();
    expect(parseJson(new Uint8Array([0x22, 0xff, 0x22]))).toBeUndefined();
  });
});
