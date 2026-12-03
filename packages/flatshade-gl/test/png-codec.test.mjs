import test from "node:test";
import assert from "node:assert/strict";
import { encodeRgba, encodeIds, decodePng } from "../src/png-codec.js";

test("an RGBA image survives an encode and a decode", () => {
  const w = 5;
  const h = 3;
  const rgba = new Uint8Array(w * h * 4).map((_, i) => (i * 37) & 255);
  const back = decodePng(encodeRgba(w, h, rgba));
  assert.equal(back.width, w);
  assert.equal(back.height, h);
  assert.equal(back.channels, 4);
  assert.deepEqual([...back.data], [...rgba]);
});

test("ids up to 255 are written indexed, more than that as 16-bit grey", () => {
  const small = decodePng(encodeIds(4, 2, Uint16Array.from([0, 1, 2, 3, 3, 2, 1, 0]), 3));
  assert.equal(small.depth, 8);
  assert.ok(small.palette);
  assert.deepEqual([...small.data], [0, 1, 2, 3, 3, 2, 1, 0]);
  const big = decodePng(encodeIds(3, 1, Uint16Array.from([0, 300, 65535]), 65535));
  assert.equal(big.depth, 16);
  assert.deepEqual([...big.data], [0, 300, 65535]);
});

test("a file that is not a PNG is refused", () => {
  assert.throws(() => decodePng(Buffer.from("hello world")), /not a PNG/);
});
