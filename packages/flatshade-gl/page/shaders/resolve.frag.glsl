// Last pass, to the canvas: box average of the supersampled frame down to the output size, then
// grain. The grain is integer noise of (pixel, frame index, seed) and nothing else.
uniform sampler2D tColour;
uniform int uSsaa;
uniform uint uFrame;
uniform uint uSeed;
uniform float uGrain;

layout(location = 0) out vec4 oColour;

uint pcg(uint v) {
  uint s = v * 747796405u + 2891336453u;
  uint word = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
  return (word >> 22u) ^ word;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  ivec2 o = p * uSsaa;
  vec3 sum = vec3(0.0);
  for (int y = 0; y < uSsaa; y++) {
    for (int x = 0; x < uSsaa; x++) sum += texelFetch(tColour, o + ivec2(x, y), 0).rgb;
  }
  vec3 c = sum / float(uSsaa * uSsaa);
  if (uGrain > 0.0) {
    uint h = pcg(uint(p.x) + pcg(uint(p.y) + pcg(uFrame + pcg(uSeed + 1013u))));
    c += (float(h & 65535u) / 65535.0 - 0.5) * uGrain;
  }
  oColour = vec4(clamp(c, 0.0, 1.0), 1.0);
}
