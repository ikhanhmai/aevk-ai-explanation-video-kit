// Bloom, next level down: average of the 2 x 2 texels above (edge texels repeat).
uniform sampler2D tSrc;
uniform ivec2 uSize;

layout(location = 0) out vec4 oColour;

void main() {
  ivec2 o = ivec2(gl_FragCoord.xy) * 2;
  vec3 sum = vec3(0.0);
  for (int y = 0; y < 2; y++) {
    for (int x = 0; x < 2; x++) sum += texelFetch(tSrc, min(o + ivec2(x, y), uSize - 1), 0).rgb;
  }
  oColour = vec4(sum * 0.25, 1.0);
}
