// Places the triangles of a frame. Positions arrive in pixels of the output frame, y down, with
// the layer-biased NDC depth that the flatshade rasteriser compares. The scene is drawn at
// supersampled resolution into the same clip space, so no scale is needed here.
//
// w is the distance along the view direction. u and v (world x and y) are interpolated as
// u/w, v/w and 1/w: with a clip w of 1 the rasteriser interpolates linearly in screen space,
// which is exactly right for those three quantities, and the fragment shader divides.
in vec4 aPos;
in vec2 aUv;
in float aFace;

uniform vec2 uFrameSize;
uniform sampler2D tFaces;
uniform sampler2D tEntities;
uniform int uSkipSoft;

out vec3 vUvw;
flat out float vFace;

void main() {
  vFace = aFace;
  vUvw = vec3(aUv / aPos.w, 1.0 / aPos.w);
  if (uSkipSoft != 0) {
    int face = int(aFace + 0.5);
    int entity = int(texelFetch(tFaces, texelOf(face * 2 + 1), 0).x + 0.5);
    if (entity > 0 && texelFetch(tEntities, texelOf((entity - 1) * 2), 0).y > 0.0) {
      gl_Position = vec4(2.0, 2.0, 2.0, 1.0); // outside the clip volume: the face is not drawn
      return;
    }
  }
  vec2 ndc = vec2(aPos.x / uFrameSize.x * 2.0 - 1.0, 1.0 - aPos.y / uFrameSize.y * 2.0);
  // Half the NDC depth, so the layer bias can push a face past the near plane without clipping it.
  gl_Position = vec4(ndc, aPos.z * 0.5, 1.0);
}
