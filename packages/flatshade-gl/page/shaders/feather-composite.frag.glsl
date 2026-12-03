// Puts the feathered soft objects over the frame drawn without them. The soft layer shows only
// where it is in front of what the frame drawn without soft objects has there, so a nearer hard
// object keeps its crisp edge over a soft one.
uniform sampler2D tBehind;
uniform sampler2D tBehindAux;
uniform sampler2D tColour;
uniform sampler2D tShape;
uniform vec2 uSize;

layout(location = 0) out vec4 oColour;

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 behind = texelFetch(tBehind, p, 0).rgb;
  vec2 uv = gl_FragCoord.xy / uSize;
  vec4 soft = texture(tColour, uv);
  float cover = min(soft.a, 1.0);
  if (cover <= 0.0) {
    oColour = vec4(behind, 1.0);
    return;
  }
  float softDist = texture(tShape, uv).y / soft.a;
  float baseDist = texelFetch(tBehindAux, p, 0).x;
  float visible = baseDist >= softDist - (0.002 * softDist + 0.01) ? 1.0 : 0.0;
  oColour = vec4(behind * (1.0 - cover * visible) + soft.rgb * visible, 1.0);
}
