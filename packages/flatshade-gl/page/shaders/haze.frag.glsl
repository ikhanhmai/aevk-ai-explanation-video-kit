// Depth haze: pulls colour toward the haze colour with the view distance, between near and far.
// Background pixels (face 0) have no distance and are left alone.
uniform sampler2D tColour;
uniform sampler2D tAux;
uniform sampler2D tId;
uniform vec3 uHaze;
uniform vec3 uRange; // near, far, strength

layout(location = 0) out vec4 oColour;

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 c = texelFetch(tColour, p, 0).rgb;
  if (faceOfId(texelFetch(tId, p, 0)) != 0) {
    float w = texelFetch(tAux, p, 0).x;
    c = mix(c, uHaze, uRange.z * smoothstep(uRange.x, uRange.y, w));
  }
  oColour = vec4(c, 1.0);
}
