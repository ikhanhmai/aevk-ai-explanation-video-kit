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
//   3 feather   soft objects: blur their edges against what is behind (output resolution), then haze
//   4 bloom     the emit mask, a fixed mip chain
//   5 grade     bloom added, key light, saturation, curve, vignette
//   6 resolve   box filter to the output size, then grain, to the canvas
//
// With a `grid` (look-gl/0.2) every pass above runs on a pixel grid of the output size divided by
// the grid scale, at one sample per pixel, and the last pass, present, shows it by nearest
// neighbour at exactly that scale (grain and vignette there too when the look asks for them after
// the upscale). The grid passes are compiled with PIXEL_GRID defined; without a grid the shader
// sources, and so the bytes of a frame, are those of a look without the grid keys.
import * as THREE from "three";
import { SceneGeometryBuffers } from "./scene-geometry-buffers.js";

const SHADER_FILES = [
  "common", "fullscreen.vert", "scene.vert", "scene.frag", "outline-mask.frag", "outline-draw.frag",
  "feather-prep.frag", "feather-blur.frag", "feather-composite.frag", "haze.frag",
  "bloom-bright.frag", "bloom-down.frag", "bloom-up.frag", "grade.frag", "resolve.frag", "grid-present.frag",
];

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
 */
export function buildPassGraph({ renderer, look, shaders, width, height, hasSoft }) {
  const gl = renderer.getContext();
  const grid = look.grid;
  // n output pixels to an art pixel; iw x ih is the size every pass works at before the last one
  const n = grid ? grid.scale : 1;
  const iw = width / n;
  const ih = height / n;
  const ssaa = look.ssaa; // 1 with a grid
  const sw = iw * ssaa;
  const sh = ih * ssaa;
  const buffers = new SceneGeometryBuffers(look);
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

  const sceneUniforms = () => ({
    uFrameSize: { value: v2(width, height) },
    uSkipSoft: { value: 0 },
    tFaces: tex(buffers.faceTex),
    tEntities: tex(buffers.entityTex),
    tPaints: tex(buffers.paintTex),
  });
  const opaqueMaterial = material("scene.vert", "scene.frag", sceneUniforms(), {
    depthTest: true, depthWrite: true, depthFunc: THREE.LessDepth,
  });
  const overlayMaterial = material("scene.vert", "scene.frag", sceneUniforms(), {
    depthTest: true, depthWrite: false, depthFunc: THREE.LessEqualDepth,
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

  const featherPrep = hasSoft ? post("feather-prep.frag", {
    tColour: tex(), tId: tex(), tAux: tex(), tFaces: tex(buffers.faceTex), tEntities: tex(buffers.entityTex), uSsaa: { value: ssaa },
  }, gridDefines) : null;
  const featherBlur = hasSoft ? post("feather-blur.frag", {
    tColour: tex(), tShape: tex(), uDir: { value: v2(1, 0) }, uSize: { value: v2(iw, ih) }, uRadius: { value: 1 },
  }) : null;
  const featherComposite = hasSoft ? post("feather-composite.frag", {
    tBehind: tex(), tBehindAux: tex(), tColour: tex(), tShape: tex(), uSize: { value: v2(sw, sh) },
  }) : null;

  const hazePass = look.haze ? post("haze.frag", {
    tColour: tex(), tAux: tex(), tId: tex(), uHaze: { value: hexToVec3(look.haze.colour) },
    uRange: { value: new THREE.Vector3(look.haze.near, look.haze.far, look.haze.strength) },
  }) : null;

  // bloom: fixed mip chain of half-output resolution downward
  let bloom = null;
  if (look.bloom) {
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
  const gradeOn = Boolean(look.bloom || look.key || look.grade || vignetteInGrade);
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
    });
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

  /** Draws one frame of the scene held by `handle` at time `t` to the canvas. */
  function render(handle, t, frameIndex) {
    const fr = buffers.update(handle, t, width, height);
    const background = hexBackground(fr.tables.background);
    drawScene(F, 0, background);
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
      fullscreen(gradePass, out);
      colourTarget_ = out;
      colour = out.texture;
    }
    resolvePass.uniforms.tColour.value = colour;
    resolvePass.uniforms.uFrame.value = frameIndex >>> 0;
    fullscreen(resolvePass, null);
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
    for (const rt of [F, behindScene, mask, softA, softB, ...pool].filter(Boolean)) rt.dispose();
    if (bloom) for (const rt of [...bloom.down, ...bloom.up]) rt.dispose();
  }

  return {
    render, readEntityIds, dispose, buffers,
    idSize: [iw, ih],
    passes: { outline: needsOutline, soft: hasSoft, haze: Boolean(hazePass), bloom: Boolean(bloom), grade: gradeOn },
  };
}
