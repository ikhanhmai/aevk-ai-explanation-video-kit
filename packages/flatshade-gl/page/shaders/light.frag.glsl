// Light, as a multiplier of the surface colour: ambient by depth band, a key light, point lights taken
// from the emitting objects, and a contact shade from soft objects. There are no surface normals in the
// scene format, so the key acts on a facing taken from the face's paint (see facingOf); everything else
// depends on the pixel's depth and position only. No occlusion, no bounce.
//
//   background pixels (face 0) and pixels of emitting objects are left as they are
//   lit = colour * (ambient + key + sum of points) * contact
//   a point's falloff is smooth, or with POINT_STEPS defined (look `light.points.steps`) whole steps of 1 / POINT_STEPS
//   lit is then scaled down to the luma ceiling `uClamp` (when above 0), so emitters stay the brightest
//
// uMode 1 writes the light itself, as it would light a white surface, for the light debug view.
uniform sampler2D tColour;
uniform sampler2D tId;
uniform sampler2D tAux;
uniform sampler2D tFaces;
uniform sampler2D tEntities;
uniform sampler2D tPaints;
uniform vec2 uSize;
uniform int uMode;
uniform float uClamp;

uniform int uBands;               // ambient bands, near to far; none: ambient 1
uniform float uBandTo[8];         // a pixel belongs to the first band whose `to` is at least its view distance
uniform vec3 uBandLight[8];       // tint times level

uniform int uKeyOn;
uniform vec3 uKeyDir;             // unit, toward the light, x right, y down, z toward the viewer
uniform vec2 uKey;                // strength, wrap

uniform int uPointCount;
uniform vec2 uPointAt[16];        // frame position, 0..1, y up
uniform float uPointRadius[16];   // in frame heights
uniform vec3 uPointLight[16];     // colour times strength
uniform float uAspect;            // frame width over height

#ifdef CONTACT
uniform sampler2D tSoftColour;    // blurred soft objects: colour and coverage
uniform sampler2D tSoftShape;     // sigma, view distance, blurred coverage of soft objects that do not emit
uniform sampler2D tBehindAux;     // view distance of the frame drawn without soft objects
uniform float uContact;
#endif

layout(location = 0) out vec4 oColour;

float lumaOf(vec3 c) {
  return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

// The normal the key light sees. A face with a linear gradient leans 45 degrees toward the brighter end of
// the gradient (the side that faces the light in a shaded drawing); any other face is flat to the viewer.
vec3 facingOf(int paintPlusOne) {
  if (paintPlusOne == 0) return vec3(0.0, 0.0, 1.0);
  int paint = paintPlusOne - 1;
  vec4 head = texelFetch(tPaints, ivec2(0, paint), 0);
  if (head.x > 0.5) return vec3(0.0, 0.0, 1.0);
  vec4 geom = texelFetch(tPaints, ivec2(1, paint), 0);
  vec2 along = vec2(geom.z - geom.x, -(geom.w - geom.y)); // world y is up, the screen's is down
  if (dot(along, along) < 1e-12) return vec3(0.0, 0.0, 1.0);
  int count = int(head.y + 0.5);
  float first = lumaOf(texelFetch(tPaints, ivec2(2, paint), 0).yzw);
  float last = lumaOf(texelFetch(tPaints, ivec2(1 + count, paint), 0).yzw);
  vec2 lean = normalize(along);
  if (first > last) lean = -lean;
  return normalize(vec3(lean, 1.0));
}

void main() {
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec3 colour = uMode == 1 ? vec3(1.0) : texelFetch(tColour, p, 0).rgb;
  int face = faceOfId(texelFetch(tId, p, 0));
  if (face == 0) {
    oColour = vec4(colour, 1.0);
    return;
  }
  vec4 link = texelFetch(tFaces, texelOf(face * 2 + 1), 0);
  int entity = int(link.x + 0.5);
  float emit = entity > 0 ? texelFetch(tEntities, texelOf((entity - 1) * 2), 0).x : 0.0;
  if (emit > 0.0) {
    oColour = vec4(colour, 1.0);
    return;
  }

  vec2 uv = gl_FragCoord.xy / uSize;
  float w = texelFetch(tAux, p, 0).x;
  vec3 light = vec3(1.0);
  if (uBands > 0) {
    light = uBandLight[uBands - 1];
    for (int i = 0; i < 8; i++) {
      if (i >= uBands) break;
      if (w <= uBandTo[i]) {
        light = uBandLight[i];
        break;
      }
    }
  }
  if (uKeyOn != 0) {
    float facing = dot(facingOf(int(link.z + 0.5)), uKeyDir);
    light += uKey.x * clamp((facing + uKey.y) / (1.0 + uKey.y), 0.0, 1.0);
  }
  for (int i = 0; i < 16; i++) {
    if (i >= uPointCount) break;
    float t = length((uv - uPointAt[i]) * vec2(uAspect, 1.0)) / uPointRadius[i];
    float f = max(1.0 - t * t, 0.0);
#ifdef POINT_STEPS
    // stepped pool: the falloff rounded up to a whole step, so the pool is POINT_STEPS hard bands that reach as far as
    // the smooth one; on a grid this runs once per art pixel, so every band edge is a whole art pixel
    light += uPointLight[i] * (ceil(f * f * float(POINT_STEPS)) / float(POINT_STEPS));
#else
    light += uPointLight[i] * (f * f);
#endif
  }
#ifdef CONTACT
  vec4 soft = texture(tSoftColour, uv);
  if (soft.a > 0.0) {
    float softDist = texture(tSoftShape, uv).y / soft.a;
    float baseDist = texelFetch(tBehindAux, p, 0).x;
    float visible = baseDist >= softDist - (0.002 * softDist + 0.01) ? 1.0 : 0.0;
    light *= 1.0 - uContact * min(texture(tSoftShape, uv).z, 1.0) * visible;
  }
#endif

  vec3 lit = colour * light;
  if (uClamp > 0.0) {
    float luma = lumaOf(lit);
    if (luma > uClamp) lit *= uClamp / luma;
  }
  oColour = vec4(lit, 1.0);
}
