// Reads what `render --packed` and `render-parts` write.
import { frameChecksum, unpackFrame } from "../../src/art-frame-codec.js";

/** A packed stream as { width, height, frames }, a Uint32Array of RGBA words for every frame. Throws on a damaged one. */
export function readPacked(bytes) {
  const words = new Uint32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
  if (bytes.subarray(0, 8).toString("latin1") !== "FSGLPACK") throw new Error("not a packed stream");
  const [width, height, count] = words.subarray(2, 5);
  const held = new Uint32Array(width * height);
  const frames = [];
  let at = 5;
  while (at < words.length) {
    const [length, checksum, fromEmpty] = words.subarray(at, at + 3);
    if (fromEmpty) held.fill(0);
    unpackFrame(words.subarray(at + 3, at + 3 + length), held);
    if (frameChecksum(held) !== checksum) throw new Error(`frame ${frames.length} is damaged`);
    frames.push(held.slice());
    at += 3 + length;
  }
  if (frames.length !== count) throw new Error(`${frames.length} frames, the head says ${count}`);
  return { width, height, frames };
}
