// First step of the edge feather. At output resolution, collects what the blur needs from the
// supersampled frame, as the average over each output pixel's samples:
//   0: colour times coverage, and coverage, where coverage is the share of samples whose visible
//      object has soft above 0;
//   1: sigma times coverage, and view distance times coverage. sigma is soft / 4, in output pixels
//      (in art pixels on a pixel grid, PIXEL_GRID defined). With CONTACT defined, shape z is the coverage
//      by soft objects that do not emit (the objects that cast a contact shade).
uniform sampler2D tColour;
uniform sampler2D tId;
uniform sampler2D tAux;
uniform sampler2D tFaces;
uniform sampler2D tEntities;
uniform int uSsaa;

layout(location = 0) out vec4 oColour;
layout(location = 1) out vec4 oShape;

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 colour = vec3(0.0);
  float sigma = 0.0;
  float dist = 0.0;
  float cover = 0.0;
  float shade = 0.0;
  for (int sy = 0; sy < uSsaa; sy++) {
    for (int sx = 0; sx < uSsaa; sx++) {
      ivec2 q = p * uSsaa + ivec2(sx, sy);
      int face = faceOfId(texelFetch(tId, q, 0));
      int entity = int(texelFetch(tFaces, texelOf(face * 2 + 1), 0).x + 0.5);
      float soft = entity > 0 ? texelFetch(tEntities, texelOf((entity - 1) * 2), 0).y : 0.0;
      if (soft > 0.0) {
        colour += texelFetch(tColour, q, 0).rgb;
#ifdef PIXEL_GRID
        sigma += soft * 0.25 / float(PIXEL_GRID);
#else
        sigma += soft * 0.25;
#endif
        dist += texelFetch(tAux, q, 0).x;
        cover += 1.0;
#ifdef CONTACT
        if (texelFetch(tEntities, texelOf((entity - 1) * 2), 0).x <= 0.0) shade += 1.0;
#endif
      }
    }
  }
  float n = float(uSsaa * uSsaa);
  oColour = vec4(colour / n, cover / n);
  oShape = vec4(sigma / n, dist / n, shade / n, 1.0);
}
