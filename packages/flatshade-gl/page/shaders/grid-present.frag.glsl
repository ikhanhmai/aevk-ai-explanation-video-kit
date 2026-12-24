// Last pass on a pixel grid, to the canvas: every art pixel of the grid-sized frame becomes a block
// of PIXEL_GRID x PIXEL_GRID output pixels (nearest neighbour, exact). Then the vignette, when the
// look runs it after the upscale, and the grain: integer noise of (pixel, frame index, seed), the
// pixel being the art pixel unless the look runs the grain after the upscale.
uniform sampler2D tColour;
uniform uint uFrame;
uniform uint uSeed;
uniform float uGrain;
uniform int uGrainAfter;
uniform vec3 uVignette;  // strength (0: off), radius, softness
uniform vec2 uSize;      // output size
#ifdef TILE
uniform int uTileY;      // the first row of the frame's tile: captured frames lie one above the other in one target
#endif

layout(location = 0) out vec4 oColour;

uint pcg(uint v) {
  uint s = v * 747796405u + 2891336453u;
  uint word = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
  return (word >> 22u) ^ word;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
#ifdef TILE
  p.y -= uTileY;
#endif
  ivec2 q = p / PIXEL_GRID;
  vec3 c = texelFetch(tColour, q, 0).rgb;
  if (uVignette.x > 0.0) {
    // as in grade.frag.glsl, at output pixels
    vec2 uv = gl_FragCoord.xy / uSize;
    vec2 centred = vec2(uv.x, 1.0 - uv.y) * 2.0 - 1.0;
    float d = length(centred) * 0.70710678;
    c *= 1.0 - uVignette.x * smoothstep(uVignette.y, uVignette.y + uVignette.z, d);
  }
  if (uGrain > 0.0) {
    ivec2 g = uGrainAfter != 0 ? p : q;
    uint h = pcg(uint(g.x) + pcg(uint(g.y) + pcg(uFrame + pcg(uSeed + 1013u))));
    c += (float(h & 65535u) / 65535.0 - 0.5) * uGrain;
  }
  oColour = vec4(clamp(c, 0.0, 1.0), 1.0);
}
