// Adds the bloom (some of it landing on surfaces, when the look asks), then the grade: key light wash,
// saturation, tone curve and vignette, in that order. Each is off when its uniform says so; the curve is a 256-entry table interpolated
// linearly.
uniform sampler2D tColour;
uniform sampler2D tBloom;
uniform vec2 uSize;
uniform float uBloomStrength;
uniform vec3 uKey;       // direction x, y (unit, y down), strength
uniform float uSaturation;
uniform int uUseCurve;
uniform float uCurve[256];
uniform vec3 uVignette;  // strength, radius, softness
#ifdef BLOOM_LAND
uniform sampler2D tEmit; // the emit attachment of the scene, at this size
uniform float uBloomLand;
#endif

layout(location = 0) out vec4 oColour;

void main() {
  vec2 uv = gl_FragCoord.xy / uSize;           // 0..1, y up
  vec2 centred = vec2(uv.x, 1.0 - uv.y) * 2.0 - 1.0; // -1..1, y down
  vec3 c = texelFetch(tColour, ivec2(gl_FragCoord.xy), 0).rgb;
  if (uBloomStrength > 0.0) {
#ifdef BLOOM_LAND
    // the share uBloomLand of the glow lands on surfaces that do not emit: light times the surface colour
    vec3 glow = texture(tBloom, uv).rgb * uBloomStrength;
    vec3 emitted = texelFetch(tEmit, ivec2(gl_FragCoord.xy), 0).rgb;
    c += emitted.r + emitted.g + emitted.b > 0.0 ? glow : glow * (1.0 - uBloomLand) + glow * c * uBloomLand;
#else
    c += texture(tBloom, uv).rgb * uBloomStrength;
#endif
  }
  c *= 1.0 + uKey.z * dot(uKey.xy, centred);
  float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
  c = mix(vec3(luma), c, uSaturation);
  c = clamp(c, 0.0, 1.0);
  if (uUseCurve != 0) {
    vec3 x = c * 255.0;
    ivec3 i0 = min(ivec3(x), ivec3(254));
    vec3 f = x - vec3(i0);
    c = vec3(
      mix(uCurve[i0.r], uCurve[i0.r + 1], f.r),
      mix(uCurve[i0.g], uCurve[i0.g + 1], f.g),
      mix(uCurve[i0.b], uCurve[i0.b + 1], f.b));
  }
  float d = length(centred) * 0.70710678;      // 1 at the corners
  c *= 1.0 - uVignette.x * smoothstep(uVignette.y, uVignette.y + uVignette.z, d);
  oColour = vec4(clamp(c, 0.0, 1.0), 1.0);
}
