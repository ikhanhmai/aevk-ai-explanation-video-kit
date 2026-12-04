// Debug views of the scene attachments, for the stills of a look round:
//   uMode 0: depth, near is light (1 / (1 + w / 16) of the view distance w; the background is nearly black)
//   uMode 1: ids, one colour per object (golden-angle hue), black for the background
uniform sampler2D tId;
uniform sampler2D tAux;
uniform sampler2D tFaces;
uniform int uMode;

layout(location = 0) out vec4 oColour;

vec3 hsv(float h, float s, float v) {
  vec3 k = clamp(abs(fract(h + vec3(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0, 0.0, 1.0);
  return v * mix(vec3(1.0), k, s);
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  if (uMode == 0) {
    float v = 1.0 / (1.0 + texelFetch(tAux, p, 0).x / 16.0);
    oColour = vec4(vec3(v), 1.0);
    return;
  }
  int face = faceOfId(texelFetch(tId, p, 0));
  int entity = int(texelFetch(tFaces, texelOf(face * 2 + 1), 0).x + 0.5);
  oColour = vec4(entity == 0 ? vec3(0.0) : hsv(fract(float(entity) * 0.61803398875), 0.65, 0.95), 1.0);
}
