// Snaps the frame to the palette, on the art pixel grid, before the upscale. The 64-cubed table
// (see src/palette-assets.js) gives, for the colour's cell, the nearest palette entry `a`, the nearest
// other entry `b` of the same ramp, and t, how far from a toward b the colour lies (0 to 1/2, since a is the
// nearer). With uDither 0 the answer is a. Otherwise b replaces a where an ordered matrix, anchored to the
// art pixel, falls below the dither share u: u is t within a band of width uDither / 2 below the halfway
// point (the whole 0 to 1/2 range at uDither 1, so the average colour is the input's; a narrower band
// dithers only near the border between a and b). Every fetch is exact: no filtering.
uniform sampler2D tColour;
uniform sampler2D tLut;      // 512 x 512, 8 x 8 tiles of 64 x 64: tile = blue cell, then (red, green)
uniform sampler2D tPalette;  // N x 1: the palette colours
uniform float uDither;       // 0 to 1
uniform int uMatrixBits;     // 2: 4 x 4 matrix, 3: 8 x 8

layout(location = 0) out vec4 oColour;

// Ordered threshold index of an art pixel in the 2^bits square Bayer matrix: the matrix of size 2n is
// four times the matrix of size n plus the 2 x 2 matrix [[0, 2], [3, 1]] of the quadrant.
int bayerIndex(ivec2 p, int bits) {
  int v = 0;
  for (int i = 0; i < 3; i++) {
    if (i >= bits) break;
    int xb = (p.x >> i) & 1;
    int yb = (p.y >> i) & 1;
    int digit = yb == 0 ? (xb == 0 ? 0 : 2) : (xb == 0 ? 3 : 1);
    v += digit << (2 * (bits - 1 - i));
  }
  return v;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 c = clamp(texelFetch(tColour, p, 0).rgb, 0.0, 1.0);
  ivec3 c8 = ivec3(c * 255.0 + 0.5);
  ivec3 cell = (c8 * 63 + 127) / 255;
  vec4 entry = texelFetch(tLut, ivec2((cell.b & 7) * 64 + cell.r, (cell.b >> 3) * 64 + cell.g), 0);
  int a = int(entry.r * 255.0 + 0.5);
  int b = int(entry.g * 255.0 + 0.5);
  int pick = a;
  if (uDither > 0.0 && b != a) {
    float band = 0.5 * uDither;
    float u = 0.5 * clamp((entry.b - (0.5 - band)) / band, 0.0, 1.0);
    float threshold = (float(bayerIndex(p, uMatrixBits)) + 0.5) / float(1 << (2 * uMatrixBits));
    if (u > threshold) pick = b;
  }
  oColour = vec4(texelFetch(tPalette, ivec2(pick, 0), 0).rgb, 1.0);
}
