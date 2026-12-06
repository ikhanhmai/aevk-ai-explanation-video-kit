// Marks the pixels next to a face boundary, like the CPU rasteriser marks both samples of every
// adjacent pair whose ids differ. The pair belongs to the nearer of the two faces, and draws only
// when that face's object has an outline; a decal without an outline therefore draws none.
// On a pixel grid (PIXEL_GRID defined) only the pixel on the far side of the boundary is marked, so
// that a line of one art pixel lies outside the nearer face, as a sprite's outline lies outside its
// silhouette. At equal depth the face drawn later (the higher number: a decal over its object) is
// the nearer one, so a decal without an outline draws none.
// Output 0: owner entity number in red (low byte) and green (high byte), blue 1 when marked.
// Output 1: the owner's view distance in red, so that where two lines overlap equally the nearer wins.
uniform sampler2D tId;
uniform sampler2D tDepth;
uniform sampler2D tAux;
uniform sampler2D tFaces;
uniform sampler2D tEntities;
uniform ivec2 uSize;

layout(location = 0) out vec4 oMask;
layout(location = 1) out vec4 oNear;

int entityOfFace(int face) {
  return int(texelFetch(tFaces, texelOf(face * 2 + 1), 0).x + 0.5);
}

bool outlined(int entity) {
  return entity > 0 && texelFetch(tEntities, texelOf((entity - 1) * 2), 0).z > 0.5;
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  int face = faceOfId(texelFetch(tId, p, 0));
  float depth = texelFetch(tDepth, p, 0).r;
  int owner = 0;
  float ownerDepth = 2.0;
  float ownerDist = 0.0;
  ivec2 steps[4] = ivec2[4](ivec2(1, 0), ivec2(-1, 0), ivec2(0, 1), ivec2(0, -1));
  for (int i = 0; i < 4; i++) {
    ivec2 q = p + steps[i];
    if (q.x < 0 || q.y < 0 || q.x >= uSize.x || q.y >= uSize.y) continue;
    int other = faceOfId(texelFetch(tId, q, 0));
    if (other == face) continue;
    float otherDepth = texelFetch(tDepth, q, 0).r;
    bool otherNearer = otherDepth < depth;
#ifdef PIXEL_GRID
    if (!(otherNearer || (otherDepth == depth && other > face))) continue;
    otherNearer = true;
#endif
    int nearerEntity = entityOfFace(otherNearer ? other : face);
    float nearerDepth = otherNearer ? otherDepth : depth;
    if (outlined(nearerEntity) && nearerDepth < ownerDepth) {
      owner = nearerEntity;
      ownerDepth = nearerDepth;
      ownerDist = texelFetch(tAux, otherNearer ? q : p, 0).x;
    }
  }
  oNear = vec4(ownerDist, 0.0, 0.0, 1.0);
  if (owner == 0) {
    oMask = vec4(0.0);
  } else {
    oMask = vec4(float(owner & 255) / 255.0, float(owner >> 8) / 255.0, 1.0, 1.0);
  }
}
