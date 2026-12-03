// One direction of the edge feather: a Gaussian blur whose width belongs to the source. Every
// tap spreads its coverage with its own sigma, normalised to a total weight of 1, so the interior
// of an object stays at coverage 1 and its edge falls off over about `soft` pixels. The sigma of
// a blurred pixel is the coverage-weighted mean of the sigmas that reached it.
uniform sampler2D tColour;
uniform sampler2D tShape;
uniform ivec2 uDir;
uniform ivec2 uSize;
uniform int uRadius;

layout(location = 0) out vec4 oColour;
layout(location = 1) out vec4 oShape;

float gauss(float d, float sigma) {
  if (sigma < 0.3) return d == 0.0 ? 1.0 : 0.0;
  // Sum over whole pixel offsets of exp(-d^2 / 2 sigma^2) is sigma sqrt(2 pi) (1 + 2 exp(-2 pi^2 sigma^2)).
  float norm = sigma * 2.5066282746 * (1.0 + 2.0 * exp(-19.7392088 * sigma * sigma));
  return exp(-d * d / (2.0 * sigma * sigma)) / norm;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec4 colour = vec4(0.0);
  vec4 shape = vec4(0.0);
  for (int k = -uRadius; k <= uRadius; k++) {
    ivec2 q = p + uDir * k;
    if (q.x < 0 || q.y < 0 || q.x >= uSize.x || q.y >= uSize.y) continue;
    vec4 c = texelFetch(tColour, q, 0);
    if (c.a <= 0.0) continue;
    vec4 s = texelFetch(tShape, q, 0);
    float w = gauss(float(k), s.x / c.a);
    colour += c * w;
    shape += s * w;
  }
  oColour = colour;
  oShape = shape;
}
