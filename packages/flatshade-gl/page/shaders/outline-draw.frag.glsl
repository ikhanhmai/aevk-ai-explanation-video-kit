// Draws the outlines: every marked pixel within reach contributes a line of its owner's colour and
// width. The line that reaches deepest into the pixel (half width minus distance) wins, and the
// coverage is that reach limited to one pixel, so a pixel at the edge of a line is partly covered;
// a marked pixel sits half a pixel from the boundary. Equal reach goes to the line nearer the camera.
uniform sampler2D tColour;
uniform sampler2D tMask;
uniform sampler2D tNear;
uniform sampler2D tEntities;
uniform ivec2 uSize;
uniform int uRadius;
uniform float uSsaa;

layout(location = 0) out vec4 oColour;

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 base = texelFetch(tColour, p, 0).rgb;
  float best = 0.0;
  float bestDist = 0.0;
  vec3 line = base;
  for (int dy = -uRadius; dy <= uRadius; dy++) {
    for (int dx = -uRadius; dx <= uRadius; dx++) {
      ivec2 q = p + ivec2(dx, dy);
      if (q.x < 0 || q.y < 0 || q.x >= uSize.x || q.y >= uSize.y) continue;
      vec4 m = texelFetch(tMask, q, 0);
      if (m.b < 0.5) continue;
      int entity = int(m.r * 255.0 + 0.5) + (int(m.g * 255.0 + 0.5) << 8);
      vec4 style = texelFetch(tEntities, texelOf((entity - 1) * 2 + 1), 0);
      float half_ = 0.5 * style.w * uSsaa;
      float reach = half_ - length(vec2(dx, dy));
      if (reach <= 0.0) continue;
      float dist = texelFetch(tNear, q, 0).x;
      // The line that reaches deepest into this pixel wins; equal reach goes to the one nearer the camera.
      if (reach > best + 1e-4 || (reach >= best - 1e-4 && dist < bestDist)) {
        best = max(best, reach);
        bestDist = dist;
        line = style.rgb;
      }
    }
  }
  oColour = vec4(mix(base, line, clamp(best, 0.0, 1.0)), 1.0);
}
