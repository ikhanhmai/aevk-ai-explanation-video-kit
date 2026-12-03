// Bloom, back up: this level mixed with the bilinear upsample of the level below; radius 0 keeps
// only the sharp levels, radius 1 only the widest.
uniform sampler2D tThis;
uniform sampler2D tBelow;
uniform vec2 uSize;
uniform float uRadius;

layout(location = 0) out vec4 oColour;

void main() {
  vec3 own = texelFetch(tThis, ivec2(gl_FragCoord.xy), 0).rgb;
  vec3 wide = texture(tBelow, gl_FragCoord.xy / uSize).rgb;
  oColour = vec4(mix(own, wide, uRadius), 1.0);
}
