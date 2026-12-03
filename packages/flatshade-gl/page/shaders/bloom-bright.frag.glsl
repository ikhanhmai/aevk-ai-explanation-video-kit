// Bloom, first level: box average of the emit mask over each uBlock x uBlock group of supersampled
// pixels (exact, a whole number of samples), keeping the part above the threshold luminance.
uniform sampler2D tEmit;
uniform ivec2 uSize;
uniform int uBlock;
uniform float uThreshold;

layout(location = 0) out vec4 oColour;

void main() {
  ivec2 o = ivec2(gl_FragCoord.xy) * uBlock;
  vec3 sum = vec3(0.0);
  for (int y = 0; y < uBlock; y++) {
    for (int x = 0; x < uBlock; x++) {
      ivec2 q = min(o + ivec2(x, y), uSize - 1);
      sum += texelFetch(tEmit, q, 0).rgb;
    }
  }
  vec3 c = sum / float(uBlock * uBlock);
  float lum = dot(c, vec3(0.2126, 0.7152, 0.0722));
  c *= lum > 0.0 ? max(lum - uThreshold, 0.0) / lum : 0.0;
  oColour = vec4(c, 1.0);
}
