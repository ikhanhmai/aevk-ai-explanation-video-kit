// A small PNG reader and writer on Node's zlib, for the formats flatshade and this package use:
// 8-bit grey, RGB, RGBA and indexed colour, and 16-bit grey; no interlacing. It exists so tests and
// tools can compare pixels without an image dependency.
import { deflateSync, inflateSync, crc32 } from "node:zlib";

const SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

function chunk(type, data) {
  const head = Buffer.alloc(8);
  head.writeUInt32BE(data.length, 0);
  head.write(type, 4, "latin1");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])) >>> 0, 0);
  return Buffer.concat([head, data, crc]);
}

/** Encodes `pixels` (width x height samples, `channels` per pixel, `depth` bits) as a PNG. */
function encode({ width, height, colorType, depth, channels, pixels, palette }) {
  const bytesPerPixel = (channels * depth) / 8;
  const stride = width * bytesPerPixel;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (stride + 1)] = 0; // filter type: none
    Buffer.from(pixels.buffer, pixels.byteOffset + y * stride, stride).copy(raw, y * (stride + 1) + 1);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = depth;
  ihdr[9] = colorType;
  const parts = [SIGNATURE, chunk("IHDR", ihdr)];
  if (palette) parts.push(chunk("PLTE", Buffer.from(palette)));
  parts.push(chunk("IDAT", deflateSync(raw, { level: 6 })), chunk("IEND", Buffer.alloc(0)));
  return Buffer.concat(parts);
}

/** RGBA, 8 bits per channel, rows top to bottom. */
export function encodeRgba(width, height, rgba) {
  if (rgba.length !== width * height * 4) throw new Error("encodeRgba: wrong buffer size");
  return encode({ width, height, colorType: 6, depth: 8, channels: 4, pixels: rgba });
}

/** Entity ids as an image: indexed with a palette up to 255 values, else 16-bit grey (big endian). */
export function encodeIds(width, height, ids, maxValue) {
  if (ids.length !== width * height) throw new Error("encodeIds: wrong buffer size");
  if (maxValue <= 255) {
    const pixels = Uint8Array.from(ids);
    const palette = new Uint8Array((maxValue + 1) * 3);
    for (let v = 1; v <= maxValue; v++) {
      // distinct, readable colours: golden-angle hue steps
      const h = (v * 137.508) % 360;
      const [r, g, b] = hsv(h, 0.65, 0.95);
      palette.set([r, g, b], v * 3);
    }
    return encode({ width, height, colorType: 3, depth: 8, channels: 1, pixels, palette });
  }
  const pixels = Buffer.alloc(ids.length * 2);
  for (let i = 0; i < ids.length; i++) pixels.writeUInt16BE(ids[i], i * 2);
  return encode({ width, height, colorType: 0, depth: 16, channels: 1, pixels });
}

function hsv(h, s, v) {
  const f = (n) => {
    const k = (n + h / 60) % 6;
    return Math.round(255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1))));
  };
  return [f(5), f(3), f(1)];
}

/**
 * Decodes a PNG into { width, height, channels, depth, data, palette } where `data` holds the samples
 * as read: Uint8Array for 8-bit, Uint16Array for 16-bit. Indexed images give their index values.
 */
export function decodePng(buf) {
  if (buf.length < 8 || !buf.subarray(0, 8).equals(SIGNATURE)) throw new Error("not a PNG file");
  let pos = 8;
  let ihdr = null;
  let palette = null;
  const idat = [];
  while (pos + 12 <= buf.length) {
    const len = buf.readUInt32BE(pos);
    const type = buf.toString("latin1", pos + 4, pos + 8);
    const body = buf.subarray(pos + 8, pos + 8 + len);
    if (type === "IHDR") ihdr = body;
    else if (type === "PLTE") palette = Uint8Array.from(body);
    else if (type === "IDAT") idat.push(body);
    else if (type === "IEND") break;
    pos += 12 + len;
  }
  if (!ihdr) throw new Error("PNG has no IHDR");
  const width = ihdr.readUInt32BE(0);
  const height = ihdr.readUInt32BE(4);
  const depth = ihdr[8];
  const colorType = ihdr[9];
  if (ihdr[12] !== 0) throw new Error("interlaced PNG is not supported");
  const channelsOf = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
  const channels = channelsOf[colorType];
  if (!channels || (depth !== 8 && depth !== 16)) throw new Error(`unsupported PNG (colour type ${colorType}, depth ${depth})`);
  const bpp = (channels * depth) / 8;
  const stride = width * bpp;
  const raw = inflateSync(Buffer.concat(idat));
  if (raw.length !== (stride + 1) * height) throw new Error("PNG data has the wrong size");
  const out = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const src = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    const row = out.subarray(y * stride, (y + 1) * stride);
    const prev = y > 0 ? out.subarray((y - 1) * stride, y * stride) : null;
    for (let i = 0; i < stride; i++) {
      const a = i >= bpp ? row[i - bpp] : 0;
      const b = prev ? prev[i] : 0;
      const c = prev && i >= bpp ? prev[i - bpp] : 0;
      let v = src[i];
      switch (filter) {
        case 0: break;
        case 1: v += a; break;
        case 2: v += b; break;
        case 3: v += (a + b) >> 1; break;
        case 4: {
          const p = a + b - c;
          const pa = Math.abs(p - a);
          const pb = Math.abs(p - b);
          const pc = Math.abs(p - c);
          v += pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
          break;
        }
        default: throw new Error(`bad PNG filter ${filter}`);
      }
      row[i] = v & 255;
    }
  }
  let data;
  if (depth === 8) {
    data = new Uint8Array(out.buffer, out.byteOffset, out.length);
  } else {
    data = new Uint16Array(width * height * channels);
    for (let i = 0; i < data.length; i++) data[i] = out.readUInt16BE(i * 2);
  }
  return { width, height, channels, depth, data, palette };
}
