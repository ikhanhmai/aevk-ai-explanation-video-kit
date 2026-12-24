// Builds the shader pass graph of a look once, and draws a frame through it.
//
// Everything that depends on the look or the scene (programs, materials, render targets, the
// bloom mip chain, the curve table) is created in `buildPassGraph`. `render` only refills buffers
// and sets uniforms; whether a pass runs depends on facts that do not change with the time (the
// look, whether any object is soft) and on counts in the frame (whether anything has an outline).
//
// Pass order, all at the supersampled resolution unless noted:
//   1 scene     paints and ids of the triangles (and, when objects are soft, a second scene without them)
//   2 outline   lines from the id and depth edges, in the colour and width of the object in front
//   3 feather   soft objects: blur their edges against what is behind (output resolution)
//   4 light     ambient by depth band, key, point lights from the emitting objects, contact shade, luma clamp
//   5 haze      colour pulled toward the haze colour with the view distance
//   6 bloom     the emit mask, a fixed mip chain
//   7 grade     bloom added (some of it landing on surfaces), key light, saturation, curve, vignette
//   8 snap      with a palette: every pixel to a palette colour, an ordered dither between two entries of one ramp
//   9 resolve   box filter to the output size, then grain, to the canvas
//
// A look's `view` (stills only) shows an attachment or an intermediate instead of the final frame.

// With a `grid` (look-gl/0.2) every pass above runs on a pixel grid of the output size divided by
// the grid scale, at one sample per pixel, and the last pass, present, shows it by nearest
// neighbour at exactly that scale (grain and vignette there too when the look asks for them after
// the upscale). The grid passes are compiled with PIXEL_GRID defined; without a grid the shader
// sources, and so the bytes of a frame, are those of a look without the grid keys.
import * as THREE from "three";
import { VIEWS } from "/src/look-schema-validate.js";
import { SceneGeometryBuffers, MAX_POINT_LIGHTS } from "./scene-geometry-buffers.js";

const SHADER_FILES = [
  "common", "fullscreen.vert", "scene.vert", "scene.frag", "outline-mask.frag", "outline-draw.frag",
  "feather-prep.frag", "feather-blur.frag", "feather-composite.frag", "haze.frag",
  "bloom-bright.frag", "bloom-down.frag", "bloom-up.frag", "grade.frag", "resolve.frag", "grid-present.frag",
  "light.frag", "palette-snap.frag", "debug-view.frag",
];

/** A palette or sprite atlas image as a texture read by exact fetches only: bytes as given, no filtering, no colour management. */
function bytesTexture(base64, width, height) {
  const raw = atob(base64);
  const data = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) data[i] = raw.charCodeAt(i);
  if (data.length !== width * height * 4) throw new Error(`an image has ${data.length} bytes, not ${width}x${height} RGBA`);
  const tex = new THREE.DataTexture(data, width, height, THREE.RGBAFormat, THREE.UnsignedByteType);
  tex.minFilter = THREE.NearestFilter;
  tex.magFilter = THREE.NearestFilter;
  tex.generateMipmaps = false;
  tex.flipY = false;
  tex.premultiplyAlpha = false;
  tex.colorSpace = THREE.NoColorSpace;
  tex.needsUpdate = true;
  return tex;
}

/** Fetches the GLSL sources next to the page. */
export async function loadShaders(baseUrl = "/shaders/") {
  const entries = await Promise.all(
    SHADER_FILES.map(async (name) => {
      const res = await fetch(`${baseUrl}${name}.glsl`);
      if (!res.ok) throw new Error(`cannot load shader ${name}.glsl (${res.status})`);
      return [name, await res.text()];
    }),
  );
  return Object.fromEntries(entries);
}

/** The most frames captured between two readbacks. */
const ART_TILES = 20;

const NEAREST = { minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter, generateMipmaps: false };
const LINEAR = { minFilter: THREE.LinearFilter, magFilter: THREE.LinearFilter, generateMipmaps: false };
const HALF = { type: THREE.HalfFloatType, format: THREE.RGBAFormat, depthBuffer: false, stencilBuffer: false };

const colourTarget = (w, h, filter = NEAREST, count = 1) =>
  new THREE.WebGLRenderTarget(w, h, { ...HALF, ...filter, count });

/** The four attachments of a scene pass, with a float depth texture. */
function sceneTarget(w, h) {
  const rt = new THREE.WebGLRenderTarget(w, h, { ...HALF, ...NEAREST, count: 4, depthBuffer: true });
  rt.textures[2].type = THREE.UnsignedByteType; // face id, three bytes
  const depth = new THREE.DepthTexture(w, h);
  depth.type = THREE.FloatType;
  depth.format = THREE.DepthFormat;
  depth.minFilter = THREE.NearestFilter;
  depth.magFilter = THREE.NearestFilter;
  rt.depthTexture = depth;
  return rt;
}

const hexToVec3 = (hex) => new THREE.Vector3(
  parseInt(hex.slice(1, 3), 16) / 255, parseInt(hex.slice(3, 5), 16) / 255, parseInt(hex.slice(5, 7), 16) / 255);

/** The 256-entry table of a piecewise-linear curve through the look's points. */
function curveTable(points) {
  const table = new Float32Array(256);
  for (let i = 0; i < 256; i++) {
    const x = i / 255;
    let y;
    if (x <= points[0][0]) y = points[0][1];
    else if (x >= points[points.length - 1][0]) y = points[points.length - 1][1];
    else {
      let k = 1;
      while (points[k][0] < x) k++;
      const [x0, y0] = points[k - 1];
      const [x1, y1] = points[k];
      y = y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
    }
    table[i] = y;
  }
  return table;
}

/**
 * @param {object} args
 * @param {THREE.WebGLRenderer} args.renderer  Sized to the output frame, colour management off.
 * @param {object} args.look                   A validated look (see look-schema-validate.js).
 * @param {Record<string,string>} args.shaders GLSL sources by file name.
 * @param {number} args.width                  Output width in pixels.
 * @param {number} args.height                 Output height in pixels.
 * @param {boolean} args.hasSoft               Whether any object of the scene is soft (static per scene).
 * @param {object|null} args.assets            The palette images (base64 RGBA) when the look has a `palette`.
 */
export function buildPassGraph({ renderer, look, shaders, width, height, hasSoft, assets = null }) {
  const gl = renderer.getContext();
  const grid = look.grid;
  // n output pixels to an art pixel; iw x ih is the size every pass works at before the last one
  const n = grid ? grid.scale : 1;
  const iw = width / n;
  const ih = height / n;
  const ssaa = look.ssaa; // 1 with a grid
  const sw = iw * ssaa;
  const sh = ih * ssaa;
  const buffers = new SceneGeometryBuffers(look, look.sprites ? assets.sprites.sprites : null);
  const gridDefines = grid ? { PIXEL_GRID: n } : {};
  const camera = new THREE.Camera();

  // ---- materials
  const common = shaders.common;
  const material = (vert, frag, uniforms, extra = {}) =>
    new THREE.RawShaderMaterial({
      glslVersion: THREE.GLSL3,
      vertexShader: `${common}\n${shaders[vert]}`,
      fragmentShader: `${common}\n${shaders[frag]}`,
      uniforms,
      depthTest: false,
      depthWrite: false,
      blending: THREE.NoBlending,
      side: THREE.DoubleSide,
      ...extra,
    });
  const tex = (value = null) => ({ value });
  const v2 = (x, y) => new THREE.Vector2(x, y);

  // A look with sprites compiles the scene shader with SPRITES and gives it the atlas and the sprite
  // table; a look without them compiles and binds exactly what it did before sprites.
  const atlasTexture = look.sprites ? bytesTexture(assets.sprites.rgba, assets.sprites.width, assets.sprites.height) : null;
  const sceneUniforms = () => ({
    uFrameSize: { value: v2(width, height) },
    uSkipSoft: { value: 0 },
    tFaces: tex(buffers.faceTex),
    tEntities: tex(buffers.entityTex),
    tPaints: tex(buffers.paintTex),
    ...(atlasTexture ? { tSprites: tex(buffers.spriteTex), tAtlas: tex(atlasTexture), uTargetToOutput: { value: n / ssaa } } : {}),
  });
  const spriteDefines = atlasTexture ? { defines: { SPRITES: 1 } } : {};
  const opaqueMaterial = material("scene.vert", "scene.frag", sceneUniforms(), {
    depthTest: true, depthWrite: true, depthFunc: THREE.LessDepth, ...spriteDefines,
  });
  const overlayMaterial = material("scene.vert", "scene.frag", sceneUniforms(), {
    depthTest: true, depthWrite: false, depthFunc: THREE.LessEqualDepth, ...spriteDefines,
    blending: THREE.CustomBlending,
    blendEquation: THREE.AddEquation,
    blendSrc: THREE.SrcAlphaFactor, blendDst: THREE.OneMinusSrcAlphaFactor,
    blendSrcAlpha: THREE.SrcAlphaFactor, blendDstAlpha: THREE.OneMinusSrcAlphaFactor,
  });
  const opaqueScene = new THREE.Scene();
  const overlayScene = new THREE.Scene();
  const opaqueMesh = new THREE.Mesh(buffers.opaque, opaqueMaterial);
  const overlayMesh = new THREE.Mesh(buffers.overlay, overlayMaterial);
  for (const m of [opaqueMesh, overlayMesh]) m.frustumCulled = false;
  opaqueScene.add(opaqueMesh);
  overlayScene.add(overlayMesh);

  const fsGeometry = new THREE.BufferGeometry();
  fsGeometry.setAttribute("position", new THREE.Float32BufferAttribute([-1, -1, 0, 3, -1, 0, -1, 3, 0], 3));
  const fsMesh = new THREE.Mesh(fsGeometry, opaqueMaterial);
  fsMesh.frustumCulled = false;
  const fsScene = new THREE.Scene();
  fsScene.add(fsMesh);
  const fullscreen = (mat, target) => {
    fsMesh.material = mat;
    renderer.setRenderTarget(target);
    renderer.render(fsScene, camera);
  };
  const post = (frag, uniforms, defines = {}) => material("fullscreen.vert", frag, uniforms, { defines });

  // ---- render targets
  const F = sceneTarget(sw, sh);
  const pool = [colourTarget(sw, sh), colourTarget(sw, sh), colourTarget(sw, sh)];
  const needsOutline = look.outline !== null;
  // outline mask: owner entity and flag (bytes), and the owner's view distance (half float)
  const mask = needsOutline ? new THREE.WebGLRenderTarget(sw, sh, { ...HALF, type: THREE.UnsignedByteType, ...NEAREST, count: 2 }) : null;
  if (mask) mask.textures[1].type = THREE.HalfFloatType;
  const behindScene = hasSoft ? sceneTarget(sw, sh) : null;
  if (hasSoft) pool.push(colourTarget(sw, sh));
  const softA = hasSoft ? colourTarget(iw, ih, LINEAR, 2) : null;
  const softB = hasSoft ? colourTarget(iw, ih, NEAREST, 2) : null;
  const freeTarget = (...busy) => pool.find((rt) => !busy.includes(rt));

  // ---- passes
  const outlineMask = needsOutline ? post("outline-mask.frag", {
    tId: tex(), tDepth: tex(), tAux: tex(), tFaces: tex(buffers.faceTex), tEntities: tex(buffers.entityTex), uSize: { value: v2(sw, sh) },
  }, gridDefines) : null;
  const outlineDraw = needsOutline ? post("outline-draw.frag", {
    tColour: tex(), tMask: tex(), tNear: tex(), tEntities: tex(buffers.entityTex), uSize: { value: v2(sw, sh) },
    uRadius: { value: 1 }, uSsaa: { value: ssaa },
  }, gridDefines) : null;

  // contact shade needs the coverage of the soft objects that do not emit, which the feather prep can count
  const contactOn = Boolean(hasSoft && look.light?.contact);
  const featherPrep = hasSoft ? post("feather-prep.frag", {
    tColour: tex(), tId: tex(), tAux: tex(), tFaces: tex(buffers.faceTex), tEntities: tex(buffers.entityTex), uSsaa: { value: ssaa },
  }, contactOn ? { ...gridDefines, CONTACT: 1 } : gridDefines) : null;
  const featherBlur = hasSoft ? post("feather-blur.frag", {
    tColour: tex(), tShape: tex(), uDir: { value: v2(1, 0) }, uSize: { value: v2(iw, ih) }, uRadius: { value: 1 },
  }) : null;
  const featherComposite = hasSoft ? post("feather-composite.frag", {
    tBehind: tex(), tBehindAux: tex(), tColour: tex(), tShape: tex(), uSize: { value: v2(sw, sh) },
  }) : null;

  // ---- light
  const light = look.light;
  const lightOn = Boolean(light && (light.ambient || light.key || light.points || light.clamp || contactOn));
  let lightPass = null;
  if (lightOn) {
    const bands = light.ambient ?? [];
    const bandTo = Array.from({ length: 8 }, (_, i) => (bands[i] ? bands[i].to : 0));
    const bandLight = Array.from({ length: 8 }, (_, i) => {
      if (!bands[i]) return new THREE.Vector3();
      const tint = hexToVec3(bands[i].tint);
      return tint.multiplyScalar(bands[i].level);
    });
    const dir = light.key ? new THREE.Vector3(...light.key.direction).normalize() : new THREE.Vector3(0, 0, 1);
    const none = (n, make) => Array.from({ length: n }, make);
    lightPass = post("light.frag", {
      tColour: tex(), tId: tex(), tAux: tex(), tFaces: tex(buffers.faceTex), tEntities: tex(buffers.entityTex), tPaints: tex(buffers.paintTex),
      tSoftColour: tex(), tSoftShape: tex(), tBehindAux: tex(), uContact: { value: contactOn ? light.contact.strength : 0 },
      uSize: { value: v2(sw, sh) }, uMode: { value: 0 }, uClamp: { value: light.clamp ?? 0 },
      uBands: { value: bands.length }, uBandTo: { value: bandTo }, uBandLight: { value: bandLight },
      uKeyOn: { value: light.key ? 1 : 0 }, uKeyDir: { value: dir }, uKey: { value: v2(light.key ? light.key.strength : 0, light.key ? light.key.wrap : 0) },
      uPointCount: { value: 0 }, uPointAt: { value: none(MAX_POINT_LIGHTS, () => v2(0, 0)) },
      uPointRadius: { value: none(MAX_POINT_LIGHTS, () => 1) }, uPointLight: { value: none(MAX_POINT_LIGHTS, () => new THREE.Vector3()) },
      uAspect: { value: width / height },
      // stepped pools are compiled in only when the look asks for them, so a look without `steps` keeps its program and bytes
    }, { ...(contactOn ? { CONTACT: 1 } : {}), ...(light.points?.steps ? { POINT_STEPS: light.points.steps } : {}) });
  }
  /** Sets the point lights of the frame: the look's radius and strength, or the object's own override. */
  function setPointLights(lights) {
    const u = lightPass.uniforms;
    const points = light.points;
    const used = points ? lights : [];
    u.uPointCount.value = used.length;
    used.forEach((l, i) => {
      const own = points.overrides[l.id];
      const strength = own?.strength ?? points.strength;
      u.uPointAt.value[i].set(l.x / width, 1 - l.y / height);
      u.uPointRadius.value[i] = own?.radius ?? points.radius;
      u.uPointLight.value[i].set(l.rgb[0] * strength, l.rgb[1] * strength, l.rgb[2] * strength);
    });
  }
  const debugPass = post("debug-view.frag", { tId: tex(), tAux: tex(), tFaces: tex(buffers.faceTex), uMode: { value: 0 } });

  // ---- palette snap
  const paletteTextures = look.palette ? {
    lut: bytesTexture(assets.palette.lut, 512, 512),
    colours: bytesTexture(assets.palette.colours, assets.palette.entries, 1),
  } : null;
  const snapPass = look.palette ? post("palette-snap.frag", {
    tColour: tex(), tLut: tex(paletteTextures.lut), tPalette: tex(paletteTextures.colours),
    uDither: { value: look.palette.dither }, uMatrixBits: { value: look.palette.matrix === "bayer8" ? 3 : 2 },
  }) : null;

  // A pass that cannot change a pixel is left out: haze or bloom that a look names at strength 0.
  const hazePass = look.haze?.strength > 0 ? post("haze.frag", {
    tColour: tex(), tAux: tex(), tId: tex(), uHaze: { value: hexToVec3(look.haze.colour) },
    uRange: { value: new THREE.Vector3(look.haze.near, look.haze.far, look.haze.strength) },
  }) : null;

  // bloom: fixed mip chain of half-output resolution downward
  let bloom = null;
  if (look.bloom?.strength > 0) {
    const levels = look.bloom.levels;
    const sizes = [];
    for (let i = 0; i < levels; i++) {
      sizes.push([Math.max(1, Math.ceil(iw / 2 ** (i + 1))), Math.max(1, Math.ceil(ih / 2 ** (i + 1)))]);
    }
    bloom = {
      sizes,
      down: sizes.map(([w, h]) => colourTarget(w, h, LINEAR)),
      up: sizes.slice(0, -1).map(([w, h]) => colourTarget(w, h, LINEAR)),
      bright: post("bloom-bright.frag", {
        tEmit: tex(), uSize: { value: v2(sw, sh) }, uBlock: { value: ssaa * 2 }, uThreshold: { value: look.bloom.threshold },
      }),
      downMat: post("bloom-down.frag", { tSrc: tex(), uSize: { value: v2(1, 1) } }),
      upMat: post("bloom-up.frag", {
        tThis: tex(), tBelow: tex(), uSize: { value: v2(1, 1) }, uRadius: { value: look.bloom.radius },
      }),
    };
  }

  // With a grid, grain and vignette run at the grid size unless the look puts them after the upscale.
  const vignetteAfter = Boolean(grid && look.vignette?.after_upscale);
  const grainAfter = Boolean(grid && look.grain?.after_upscale);
  const vignetteInGrade = look.vignette && !vignetteAfter;
  const vignetteUniform = (v) => (v ? new THREE.Vector3(v.strength, v.radius, v.softness) : new THREE.Vector3(0, 1, 1));
  const bloomLand = look.bloom?.land ?? 0;
  // The grade also clamps the colour to 0..1. Bloom at strength 0 keeps it for that, unless the palette snap follows,
  // which clamps before it does anything else.
  const gradeOn = Boolean(bloom || look.key || look.grade || vignetteInGrade || (look.bloom && !look.palette));
  let gradePass = null;
  if (gradeOn) {
    const key = look.key;
    const dirLength = key ? Math.hypot(key.direction[0], key.direction[1]) : 1;
    const curve = look.grade?.curve ? curveTable(look.grade.curve) : new Float32Array(256);
    gradePass = post("grade.frag", {
      tColour: tex(), tBloom: tex(), uSize: { value: v2(sw, sh) },
      uBloomStrength: { value: look.bloom ? look.bloom.strength : 0 },
      uKey: { value: key ? new THREE.Vector3(key.direction[0] / dirLength, key.direction[1] / dirLength, key.strength) : new THREE.Vector3() },
      uSaturation: { value: look.grade ? look.grade.saturation : 1 },
      uUseCurve: { value: look.grade?.curve ? 1 : 0 },
      uCurve: { value: curve },
      uVignette: { value: vignetteUniform(vignetteInGrade ? look.vignette : null) },
      ...(bloomLand > 0 ? { tEmit: tex(), uBloomLand: { value: bloomLand } } : {}),
    }, bloomLand > 0 ? { BLOOM_LAND: 1 } : {});
  }

  const grainUniforms = () => ({
    uFrame: { value: 0 }, uSeed: { value: look.grain ? look.grain.seed : 0 }, uGrain: { value: look.grain ? look.grain.amount : 0 },
  });
  // The last pass: the box filter of the supersampling, or the nearest-neighbour upscale of the grid.
  const resolvePass = grid
    ? post("grid-present.frag", {
      tColour: tex(), ...grainUniforms(), uGrainAfter: { value: grainAfter ? 1 : 0 },
      uVignette: { value: vignetteUniform(vignetteAfter ? look.vignette : null) }, uSize: { value: v2(width, height) },
    }, gridDefines)
    : post("resolve.frag", { tColour: tex(), uSsaa: { value: ssaa }, ...grainUniforms() });

  // On a grid every output pixel of a block is the art pixel's, unless the last pass adds something per output pixel.
  // Then the frame at one pixel an art pixel says it all, and the same pass can draw that instead (its grid is 1): into a
  // tile of a target that holds ART_TILES frames, which are read back in one go. Waiting for the GPU after every frame
  // costs more than drawing one.
  const artReadable = Boolean(grid) && !(vignetteAfter && look.vignette?.strength !== 0) && !(grainAfter && look.grain?.amount > 0);
  const artPass = artReadable ? post("grid-present.frag", {
    tColour: tex(), ...grainUniforms(), uGrainAfter: { value: 0 }, uVignette: { value: vignetteUniform(null) }, uSize: { value: v2(iw, ih) }, uTileY: { value: 0 },
  }, { PIXEL_GRID: 1, TILE: 1 }) : null;
  const artTiles = Math.min(ART_TILES, Math.floor(gl.getParameter(gl.MAX_TEXTURE_SIZE) / ih));
  const artTarget = artReadable
    ? new THREE.WebGLRenderTarget(iw, ih * artTiles, { ...NEAREST, type: THREE.UnsignedByteType, format: THREE.RGBAFormat, depthBuffer: false, stencilBuffer: false })
    : null;

  // ---- drawing
  /** Clears the four attachments and the depth of a scene target. */
  function clearScene(target, background) {
    renderer.setRenderTarget(target);
    const [r, g, b] = background;
    gl.clearBufferfv(gl.COLOR, 0, [r, g, b, 1]);
    gl.clearBufferfv(gl.COLOR, 1, [0, 0, 0, 0]);
    gl.clearBufferfv(gl.COLOR, 2, [0, 0, 0, 0]);
    gl.clearBufferfv(gl.COLOR, 3, [1e4, 0, 0, 0]);
    gl.clearBufferfv(gl.DEPTH, 0, [1]);
  }

  function drawScene(target, skipSoft, background) {
    clearScene(target, background);
    opaqueMaterial.uniforms.uSkipSoft.value = skipSoft;
    overlayMaterial.uniforms.uSkipSoft.value = skipSoft;
    renderer.setRenderTarget(target);
    renderer.render(opaqueScene, camera);
    renderer.render(overlayScene, camera);
  }

  /** Draws the outlines of a scene target over its colour. Returns the pool target holding the result. */
  function outlineOf(scene, colourSource, busy, radius) {
    outlineMask.uniforms.tId.value = scene.textures[2];
    outlineMask.uniforms.tDepth.value = scene.depthTexture;
    outlineMask.uniforms.tAux.value = scene.textures[3];
    fullscreen(outlineMask, mask);
    const out = freeTarget(...busy);
    outlineDraw.uniforms.tColour.value = colourSource;
    outlineDraw.uniforms.tMask.value = mask.textures[0];
    outlineDraw.uniforms.tNear.value = mask.textures[1];
    outlineDraw.uniforms.uRadius.value = radius;
    fullscreen(outlineDraw, out);
    return out;
  }

  const hexBackground = (hex) => [
    parseInt(hex.slice(1, 3), 16) / 255, parseInt(hex.slice(3, 5), 16) / 255, parseInt(hex.slice(5, 7), 16) / 255];

  const finalGrain = resolvePass.uniforms.uGrain.value;
  /** Whether the picture depends on the geometry alone: grain is the one thing that reads the frame index. */
  const still = !(finalGrain > 0);
  const finalVignette = grid ? resolvePass.uniforms.uVignette.value.clone() : null;
  /** Shows `texture` on the canvas through the last pass; a debug view has neither grain nor vignette. */
  function show(texture, frameIndex, debug) {
    resolvePass.uniforms.tColour.value = texture;
    resolvePass.uniforms.uFrame.value = frameIndex >>> 0;
    resolvePass.uniforms.uGrain.value = debug ? 0 : finalGrain;
    if (grid) resolvePass.uniforms.uVignette.value.copy(debug ? new THREE.Vector3(0, 1, 1) : finalVignette);
    fullscreen(resolvePass, null);
  }

  /**
   * Draws one frame of the scene held by `handle` at time `t` to the canvas. `view` is "final" or one of
   * VIEWS: the scene colour, the light alone, the emit mask, depth, ids, or the frame just before the palette snap.
   * With `reuse`, a frame whose draw inputs are those of the update before is not drawn (`unchanged` in the
   * result): the caller already holds its pixels. Only for a picture that does not depend on the frame index (`still`).
   * `tile` draws the final frame at the grid size into that tile, for readTiles; and on the canvas only with `canvas`.
   */
  function render(handle, t, frameIndex, view = "final", reuse = false, { tile = null, canvas = tile === null } = {}) {
    if (!VIEWS.includes(view)) throw new Error(`unknown view ${JSON.stringify(view)}; one of ${VIEWS.join(", ")}`);
    if (view === "light" && !lightPass) throw new Error('the "light" view needs a look with a light section that lights something');
    const fr = buffers.update(handle, t, width, height);
    if (reuse && still && fr.unchanged && view === "final") return fr;
    const background = hexBackground(fr.tables.background);
    drawScene(F, 0, background);
    if (view === "colour" || view === "emit") {
      show(F.textures[view === "colour" ? 0 : 1], frameIndex, true);
      return fr;
    }
    if (view === "depth" || view === "ids") {
      debugPass.uniforms.tId.value = F.textures[2];
      debugPass.uniforms.tAux.value = F.textures[3];
      debugPass.uniforms.uMode.value = view === "depth" ? 0 : 1;
      const out = freeTarget();
      fullscreen(debugPass, out);
      show(out.texture, frameIndex, true);
      return fr;
    }
    let colour = F.textures[0];
    let colourTarget_ = null; // pool target that holds `colour`, null while it is the scene's own
    const softOn = hasSoft && fr.maxSoftPx > 0;
    let behind = null;
    let behindTarget = null; // pool target that holds `behind` once it has outlines
    if (softOn) {
      drawScene(behindScene, 1, background);
      behind = behindScene.textures[0];
    }
    if (needsOutline && fr.maxOutlinePx > 0) {
      // on the grid a line is a whole number of art pixels, at least one, reaching W - 1/2 from its mark
      const radius = grid ? Math.max(1, Math.round(fr.maxOutlinePx / n)) : Math.ceil(0.5 * fr.maxOutlinePx * ssaa) + 1;
      colourTarget_ = outlineOf(F, colour, [], radius);
      colour = colourTarget_.texture;
      if (softOn) {
        behindTarget = outlineOf(behindScene, behind, [colourTarget_], radius);
        behind = behindTarget.texture;
      }
    }
    if (softOn) {
      featherPrep.uniforms.tColour.value = colour;
      featherPrep.uniforms.tId.value = F.textures[2];
      featherPrep.uniforms.tAux.value = F.textures[3];
      fullscreen(featherPrep, softA);
      const radius = Math.max(1, Math.ceil(0.75 * fr.maxSoftPx / n));
      featherBlur.uniforms.uRadius.value = radius;
      featherBlur.uniforms.uDir.value.set(1, 0);
      featherBlur.uniforms.tColour.value = softA.textures[0];
      featherBlur.uniforms.tShape.value = softA.textures[1];
      fullscreen(featherBlur, softB);
      featherBlur.uniforms.uDir.value.set(0, 1);
      featherBlur.uniforms.tColour.value = softB.textures[0];
      featherBlur.uniforms.tShape.value = softB.textures[1];
      fullscreen(featherBlur, softA);
      const out = freeTarget(colourTarget_, behindTarget);
      featherComposite.uniforms.tBehind.value = behind;
      featherComposite.uniforms.tBehindAux.value = behindScene.textures[3];
      featherComposite.uniforms.tColour.value = softA.textures[0];
      featherComposite.uniforms.tShape.value = softA.textures[1];
      fullscreen(featherComposite, out);
      colourTarget_ = out;
      colour = out.texture;
    }
    if (lightPass) {
      const u = lightPass.uniforms;
      u.tColour.value = colour;
      u.tId.value = F.textures[2];
      u.tAux.value = F.textures[3];
      // the contact shade reads the blurred soft layer of this frame only: with no soft object in view it is off
      u.uContact.value = contactOn && softOn ? light.contact.strength : 0;
      if (contactOn && softOn) {
        u.tSoftColour.value = softA.textures[0];
        u.tSoftShape.value = softA.textures[1];
        u.tBehindAux.value = behindScene.textures[3];
      }
      setPointLights(fr.lights);
      u.uMode.value = view === "light" ? 1 : 0;
      const out = freeTarget(colourTarget_);
      fullscreen(lightPass, out);
      colourTarget_ = out;
      colour = out.texture;
      if (view === "light") {
        show(colour, frameIndex, true);
        return fr;
      }
    }
    if (hazePass) {
      const out = freeTarget(colourTarget_);
      hazePass.uniforms.tColour.value = colour;
      hazePass.uniforms.tAux.value = F.textures[3];
      hazePass.uniforms.tId.value = F.textures[2];
      fullscreen(hazePass, out);
      colourTarget_ = out;
      colour = out.texture;
    }
    let bloomTexture = null;
    if (bloom) {
      const last = bloom.sizes.length - 1;
      bloom.bright.uniforms.tEmit.value = F.textures[1];
      fullscreen(bloom.bright, bloom.down[0]);
      for (let i = 1; i <= last; i++) {
        bloom.downMat.uniforms.tSrc.value = bloom.down[i - 1].texture;
        bloom.downMat.uniforms.uSize.value.set(bloom.sizes[i - 1][0], bloom.sizes[i - 1][1]);
        fullscreen(bloom.downMat, bloom.down[i]);
      }
      let below = bloom.down[last];
      for (let i = last - 1; i >= 0; i--) {
        bloom.upMat.uniforms.tThis.value = bloom.down[i].texture;
        bloom.upMat.uniforms.tBelow.value = below.texture;
        bloom.upMat.uniforms.uSize.value.set(bloom.sizes[i][0], bloom.sizes[i][1]);
        fullscreen(bloom.upMat, bloom.up[i]);
        below = bloom.up[i];
      }
      bloomTexture = below.texture;
    }
    if (gradePass) {
      const out = freeTarget(colourTarget_);
      gradePass.uniforms.tColour.value = colour;
      gradePass.uniforms.tBloom.value = bloomTexture;
      if (bloomLand > 0) gradePass.uniforms.tEmit.value = F.textures[1];
      fullscreen(gradePass, out);
      colourTarget_ = out;
      colour = out.texture;
    }
    if (view === "presnap") {
      show(colour, frameIndex, true);
      return fr;
    }
    if (snapPass) {
      const out = freeTarget(colourTarget_);
      snapPass.uniforms.tColour.value = colour;
      fullscreen(snapPass, out);
      colourTarget_ = out;
      colour = out.texture;
    }
    if (tile !== null) {
      artPass.uniforms.tColour.value = colour;
      artPass.uniforms.uFrame.value = frameIndex >>> 0;
      artPass.uniforms.uTileY.value = tile * ih;
      artTarget.viewport.set(0, tile * ih, iw, ih);
      fullscreen(artPass, artTarget);
    }
    if (canvas) show(colour, frameIndex, false);
    return fr;
  }

  /**
   * The entity number of every pixel (top row first) from the last drawn frame's id pass: one per
   * output pixel, or one per art pixel (`idSize`) with a grid.
   */
  function readEntityIds() {
    const raw = new Uint8Array(sw * sh * 4);
    renderer.readRenderTargetPixels(F, 0, 0, sw, sh, raw, undefined, 2);
    const faceWords = buffers.lastFaceWords;
    const entityOfFace = (f) => (f * 5 < faceWords.length ? faceWords[f * 5] : 0);
    const out = new Uint16Array(iw * ih);
    const pick = ssaa >> 1;
    for (let y = 0; y < ih; y++) {
      const row = sh - 1 - (y * ssaa + pick);
      for (let x = 0; x < iw; x++) {
        const o = (row * sw + x * ssaa + pick) * 4;
        out[y * iw + x] = entityOfFace(raw[o] | (raw[o + 1] << 8) | (raw[o + 2] << 16));
      }
    }
    return out;
  }

  function dispose() {
    buffers.dispose();
    for (const rt of [F, behindScene, mask, softA, softB, artTarget, ...pool].filter(Boolean)) rt.dispose();
    if (bloom) for (const rt of [...bloom.down, ...bloom.up]) rt.dispose();
    if (paletteTextures) for (const t of Object.values(paletteTextures)) t.dispose();
    if (atlasTexture) atlasTexture.dispose();
  }

  /** Reads the first `count` tiles into `out` (RGBA): one frame after the other, one pixel per art pixel, bottom row first. */
  function readTiles(count, out) {
    renderer.readRenderTargetPixels(artTarget, 0, 0, iw, ih * count, out);
  }

  return {
    render, readEntityIds, dispose, buffers, readTiles, artTiles, artReadable, still,
    idSize: [iw, ih],
    passes: { outline: needsOutline, soft: hasSoft, haze: Boolean(hazePass), bloom: Boolean(bloom), grade: gradeOn },
    // the passes of look-gl/0.3, apart from `passes` so that a look without them still shows every entry of it on
    pixelPasses: { light: lightOn, palette: Boolean(snapPass) },
  };
}
