// Shades one triangle: the face colour or its gradient, plus what the later passes read.
//
//   0 colour  rgb and the face alpha (the blend factor of translucent faces)
//   1 emit    colour times the object's emit
//   2 id      the face number in three bytes; alpha 1 where the face owns the pixel
//   3 aux     x: view distance w; alpha as for id
//
// All four are blended with the same factors, so the alpha of the id and aux attachments is 1 or
// 0 and the blend becomes a replace or a keep, exactly. A translucent face owns a pixel from
// half opacity up, as in the CPU rasteriser.
//
// tPaints, eight RGBA32F texels per paint:
//   0: (0 linear | 1 radial, stop count, 0, 0)
//   1: linear (from x, from y, to x, to y); radial (centre x, centre y, radius, 0)
//   2..7: stops (offset, r, g, b), up to six
uniform sampler2D tFaces;
uniform sampler2D tEntities;
uniform sampler2D tPaints;
#ifdef SPRITES
// A sprite object (src/sprite-binding.js) shows one cell of the atlas instead of its face colour.
//   tSprites  two RGBA32F texels per sprite row: (left, top, right, bottom) of the object as drawn, in
//             output pixels y down, and (x, y, w, h) of its cell in tAtlas, top row first
//   tAtlas    RGBA8, read by exact texel fetches only
uniform sampler2D tSprites;
uniform sampler2D tAtlas;
uniform vec2 uFrameSize;
uniform float uTargetToOutput; // output pixels per pixel of the scene target
#endif

in vec3 vUvw;
flat in float vFace;

layout(location = 0) out vec4 oColour;
layout(location = 1) out vec4 oEmit;
layout(location = 2) out vec4 oId;
layout(location = 3) out vec4 oAux;

vec4 paintTexel(int paint, int k) {
  return texelFetch(tPaints, ivec2(k, paint), 0);
}

vec3 paintColour(int paint, vec2 world) {
  vec4 head = paintTexel(paint, 0);
  vec4 geom = paintTexel(paint, 1);
  int count = int(head.y + 0.5);
  float k;
  if (head.x < 0.5) {
    vec2 d = geom.zw - geom.xy;
    k = dot(world - geom.xy, d) / max(dot(d, d), 1e-12);
  } else {
    k = length(world - geom.xy) / max(geom.z, 1e-6);
  }
  vec4 first = paintTexel(paint, 2);
  vec4 last = paintTexel(paint, 1 + count);
  if (k <= first.x) return first.yzw;
  if (k >= last.x) return last.yzw;
  vec4 a = first;
  for (int i = 1; i < 6; i++) {
    if (i >= count) break;
    vec4 b = paintTexel(paint, 2 + i);
    if (k < b.x) return mix(a.yzw, b.yzw, (k - a.x) / (b.x - a.x));
    a = b;
  }
  return last.yzw;
}

void main() {
  int face = int(vFace + 0.5);
  vec4 look = texelFetch(tFaces, texelOf(face * 2), 0);
  vec4 link = texelFetch(tFaces, texelOf(face * 2 + 1), 0);
  vec3 colour = look.rgb;
  int paint = int(link.z + 0.5);
  if (paint > 0) colour = paintColour(paint - 1, vUvw.xy / vUvw.z);
#ifdef SPRITES
  int sprite = int(link.w + 0.5);
  if (sprite > 0) {
    // The pixel's place in the object's box picks the cell's texel: nearest, never filtered or
    // rotated; on a grid, one art pixel of a cell-sized box is one texel.
    vec4 box = texelFetch(tSprites, ivec2(0, sprite - 1), 0);
    vec4 cell = texelFetch(tSprites, ivec2(1, sprite - 1), 0);
    vec2 at = vec2(gl_FragCoord.x * uTargetToOutput, uFrameSize.y - gl_FragCoord.y * uTargetToOutput);
    vec2 k = (at - box.xy) / max(box.zw - box.xy, vec2(1e-6));
    vec2 texel = clamp(floor(k * cell.zw), vec2(0.0), cell.zw - 1.0);
    vec4 px = texelFetch(tAtlas, ivec2(cell.xy + texel), 0);
    if (px.a < 0.5) discard; // a transparent texel: what lies behind shows through
    colour = px.rgb;
  }
#endif
  int entity = int(link.x + 0.5);
  float emit = entity > 0 ? texelFetch(tEntities, texelOf((entity - 1) * 2), 0).x : 0.0;
  bool overlay = link.y > 0.5;
  float owns = (!overlay || look.a >= 0.5) ? 1.0 : 0.0;

  uint f = uint(face);
  vec3 idBytes = vec3(float(f & 255u), float((f >> 8u) & 255u), float((f >> 16u) & 255u)) / 255.0;
  oColour = vec4(colour, look.a);
  oEmit = vec4(colour * emit, look.a);
  oId = vec4(idBytes, owns);
  oAux = vec4(1.0 / vUvw.z, 0.0, 0.0, owns);
}
