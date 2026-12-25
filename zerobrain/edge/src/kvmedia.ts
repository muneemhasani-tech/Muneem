// Media storage for /schedule photos and videos without R2 (25 Dec 2026).
// R2 needs a payment card on the Cloudflare account, and he pays for nothing. Workers KV is free with no card:
// values up to 25 MiB (Telegram lets a bot fetch files up to 20 MB, so every file he sends fits), 1 GB stored and
// 1,000 writes a day on the free plan. This adapter gives KV the three bucket calls the post queue uses
// (put, get, delete), so the queue works the same whichever store is bound. R2 wins when both are bound.

/** The part of R2Bucket the post queue uses. */
export interface MediaStore {
  put(key: string, bytes: Uint8Array | ArrayBuffer, opts?: { httpMetadata?: { contentType?: string } }): Promise<unknown>;
  get(key: string): Promise<{ body: ReadableStream | Uint8Array; httpMetadata?: { contentType?: string }; arrayBuffer(): Promise<ArrayBuffer> } | null>;
  delete(key: string): Promise<void>;
}

/** The queue deletes media 2 days after a post is finished; KV also drops anything left after 14 days. */
export const KV_MEDIA_TTL_S = 14 * 86_400;
/** KV's own limit for one value. */
export const KV_MAX_BYTES = 25 * 1024 * 1024;

export function kvMedia(kv: KVNamespace): MediaStore {
  return {
    async put(key, bytes, opts) {
      const buf = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
      if (buf.byteLength > KV_MAX_BYTES) throw new Error(`file too big for storage (${buf.byteLength} bytes, at most ${KV_MAX_BYTES})`);
      // KV wants an ArrayBuffer of exactly the file
      const ab = buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength) as ArrayBuffer;
      await kv.put(key, ab, { expirationTtl: KV_MEDIA_TTL_S, metadata: { ct: opts?.httpMetadata?.contentType ?? "" } });
    },
    async get(key) {
      const { value, metadata } = await kv.getWithMetadata<{ ct?: string }>(key, "arrayBuffer");
      if (!value) return null;
      const ct = metadata?.ct || undefined;
      return { body: new Uint8Array(value), httpMetadata: { contentType: ct }, arrayBuffer: async () => value };
    },
    async delete(key) {
      await kv.delete(key);
    },
  };
}
