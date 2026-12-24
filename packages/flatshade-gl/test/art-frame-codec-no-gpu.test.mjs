// The packed frame format: what the page packs is what the driver unpacks, and damage is refused.
import test from "node:test";
import assert from "node:assert/strict";
import { packFrame, unpackFrame, frameChecksum, enlargeFrame, maxPackedWords } from "../src/art-frame-codec.js";

const N = 480 * 270;
/** A repeatable pseudo-random word sequence. */
function words(seed) {
  let s = seed >>> 0;
  return () => (s = (Math.imul(s, 1664525) + 1013904223) >>> 0);
}
const pack = (cur, prev) => {
  const out = new Uint32Array(maxPackedWords(cur.length));
  return out.subarray(0, packFrame(cur, prev, out, 0));
};

test("a sequence of frames survives the trip, whatever share of the pixels changes", () => {
  const next = words(7);
  const held = new Uint32Array(N);
  let prev = new Uint32Array(N);
  for (const share of [1, 0, 0.001, 0.5, 0.99, 0]) {
    const cur = prev.map((v) => (next() / 2 ** 32 < share ? next() : v));
    unpackFrame(pack(cur, prev), held);
    assert.deepEqual(held, cur);
    assert.equal(frameChecksum(held), frameChecksum(cur));
    prev = cur;
  }
});

test("alternating pixels, the worst case, fit the stated bound, and an unchanged frame is two words", () => {
  const zero = new Uint32Array(N);
  assert.ok(pack(zero.map((_, i) => i % 2), zero).length <= maxPackedWords(N));
  assert.ok(pack(zero.map((_, i) => 1 - (i % 2)), zero).length <= maxPackedWords(N));
  assert.equal(pack(zero, zero).length, 2);
});

test("a damaged packed frame is refused or changes the checksum", () => {
  const zero = new Uint32Array(8);
  const cur = Uint32Array.from([0, 5, 5, 0, 0, 9, 0, 0]);
  const packed = pack(cur, zero);
  assert.throws(() => unpackFrame(packed.subarray(0, packed.length - 1), new Uint32Array(8)), /packed frame/);
  assert.throws(() => unpackFrame(packed, new Uint32Array(7)), /packed frame/);
  assert.throws(() => unpackFrame(packed, new Uint32Array(9)), /packed frame/);
  const wrong = packed.slice();
  wrong[2] ^= 1;
  const held = new Uint32Array(8);
  unpackFrame(wrong, held);
  assert.notEqual(frameChecksum(held), frameChecksum(cur));
});

test("enlarging makes every pixel a block and keeps the row order", () => {
  const out = enlargeFrame(Uint32Array.from([1, 2, 3, 4]), 2, 2, new Uint32Array(16));
  assert.deepEqual([...out], [1, 1, 2, 2, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 4, 4]);
});
