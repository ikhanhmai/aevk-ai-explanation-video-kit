// Shared by every program: precision, and readers for the data textures the page fills each frame.
//
//   tFaces    two RGBA32F texels per face:   (r g b alpha) and (entity, overlay, paint + 1, 0)
//   tEntities two RGBA32F texels per entity: (emit, soft, outline enabled, 0) and (r g b width in px)
//   tPaints   eight RGBA32F texels per paint (see scene.frag.glsl)
// Face 0 and entity 0 are the background. Entity number n is row n - 1 of tEntities.
precision highp float;
precision highp int;
precision highp sampler2D;

const int TEX_WIDTH = 1024;

ivec2 texelOf(int index) {
  return ivec2(index % TEX_WIDTH, index / TEX_WIDTH);
}

// The face a pixel of the id attachment names: three bytes, least significant first.
int faceOfId(vec4 id) {
  ivec3 b = ivec3(id.rgb * 255.0 + 0.5);
  return b.r | (b.g << 8) | (b.b << 16);
}
