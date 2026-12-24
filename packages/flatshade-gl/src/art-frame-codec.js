// Frames of a pixel-grid look at one pixel per art pixel, packed as the change from the frame before.
// The page packs, the driver unpacks (this file runs in both). A 1920x1080 frame on a grid of 4 is
// 480x270 pixels, and between two frames of a film most of them do not change, so a frame leaves the
// browser as a few kilobytes instead of a PNG of the full frame. Nothing is lost: every frame carries a
// checksum of its pixels, and whoever unpacks it (the driver, or `flatshade overlay`) refuses one that does not match.
//
// A packed frame is a list of 32-bit words: [same, changed, ...changed pixels] repeated until the frame
// is full. `same` pixels are those of the frame before; before the first frame every pixel is 0.

/** The most words a frame of `pixels` pixels packs into: alternating pixels, three words for each two. */
export const maxPackedWords = (pixels) => 2 * pixels + 2;

/** Packs `cur` as its change from `prev` into `out` at word `at`. Returns the end of what it wrote. */
export function packFrame(cur, prev, out, at) {
  const n = cur.length;
  let o = at;
  let i = 0;
  while (i < n) {
    const from = i;
    while (i < n && cur[i] === prev[i]) i++;
    const start = i;
    while (i < n && cur[i] !== prev[i]) i++;
    out[o++] = start - from;
    out[o++] = i - start;
    for (let k = start; k < i; k++) out[o++] = cur[k];
  }
  return o;
}

/** Turns `frame` (the frame before) into the packed frame `words`, in place. Throws on a malformed one. */
export function unpackFrame(words, frame) {
  let i = 0;
  let p = 0;
  while (p + 1 < words.length) {
    const start = i + words[p];
    const count = words[p + 1];
    if (start + count > frame.length || p + 2 + count > words.length) throw new Error("a packed frame runs past its end");
    // most runs are a few pixels, for which a view costs more than the copy
    if (count > 64) frame.set(words.subarray(p + 2, p + 2 + count), start);
    else for (let k = 0; k < count; k++) frame[start + k] = words[p + 2 + k];
    i = start + count;
    p += 2 + count;
  }
  if (p !== words.length || i !== frame.length) throw new Error(`a packed frame holds ${i} of ${frame.length} pixels`);
}

/** A 32-bit checksum of a frame's pixels (FNV-1a over words): it finds damage, it is not a signature. */
export function frameChecksum(pixels) {
  let h = 0x811c9dc5;
  for (let i = 0; i < pixels.length; i++) h = Math.imul(h ^ pixels[i], 0x01000193);
  return h >>> 0;
}

/** The output frame of an art frame: every pixel a block of `scale` x `scale`. Rows stay in their order. */
export function enlargeFrame(art, width, scale, out) {
  const wide = width * scale;
  for (let y = 0, row = 0; row < art.length; row += width, y += scale) {
    const at = y * wide;
    for (let x = 0; x < width; x++) out.fill(art[row + x], at + x * scale, at + (x + 1) * scale);
    for (let k = 1; k < scale; k++) out.copyWithin(at + k * wide, at, at + wide);
  }
  return out;
}

/** The head of a stream of `frames` packed frames: "FSGLPACK", the size, the count; 32-bit little-endian words. */
export function packedHead(width, height, frames) {
  const head = Buffer.alloc(20);
  head.write("FSGLPACK", "latin1");
  [width, height, frames].forEach((v, i) => head.writeUInt32LE(v, 8 + i * 4));
  return head;
}

/** One frame of such a stream: its length in words, its checksum, whether it is a change from an empty frame, its words. */
export function packedFrame(words, checksum, fromEmpty) {
  const out = Buffer.alloc(12 + words.byteLength);
  [words.length, checksum, fromEmpty ? 1 : 0].forEach((v, i) => out.writeUInt32LE(v, i * 4));
  Buffer.from(words.buffer, words.byteOffset, words.byteLength).copy(out, 12);
  return out;
}
