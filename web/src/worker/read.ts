/** Chunked text reading with progress, for large files in the worker. */

export const CHUNK_BYTES = 4 * 1024 * 1024;

export interface SliceableBlob {
  readonly size: number;
  slice(start: number, end: number): { arrayBuffer(): Promise<ArrayBuffer> };
}

/**
 * Read a blob as UTF-8 in chunks, calling `onProgress(loaded, total)` after
 * each chunk. Cancelling is done by terminating the worker.
 */
export async function readChunked(
  blob: SliceableBlob,
  onProgress: (loaded: number, total: number) => void,
  chunk: number = CHUNK_BYTES,
): Promise<string> {
  const decoder = new TextDecoder("utf-8");
  const parts: string[] = [];
  const total = blob.size;
  let loaded = 0;
  onProgress(0, total);
  while (loaded < total) {
    const end = Math.min(total, loaded + chunk);
    const buf = await blob.slice(loaded, end).arrayBuffer();
    parts.push(decoder.decode(buf, { stream: end < total }));
    loaded = end;
    onProgress(loaded, total);
  }
  parts.push(decoder.decode());
  return parts.join("");
}
