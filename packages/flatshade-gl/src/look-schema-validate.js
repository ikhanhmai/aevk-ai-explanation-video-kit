// Strict validation of a look-gl/0.1 to look-gl/0.4 file. Pure functions with no Node or browser
// APIs, so the CLI and the page run the same code.
//
// A look says which shader passes run and with what numbers. Every key is optional; a pass whose key
// is absent is off, and a look with nothing but `format` renders the plain scene. Unknown keys, bad
// colours and out-of-range numbers are errors that name the JSON pointer of the key.
//
// look-gl/0.2 is 0.1 plus optional keys for a coarse pixel grid: `grid`, and `after_upscale` in
// `grain` and `vignette`. look-gl/0.3 is 0.2 plus `light`, `palette` and `bloom.land`. look-gl/0.4 is 0.3
// plus `sprites` (src/sprite-binding.js: texture atlases that sprite objects of the scene show). A look renders as
// before when it has none of the keys of a later format, and those keys in a look that says an earlier
// format are refused, as flatshade does for a scene: an old file cannot drift into new meaning.

import { SPRITE_NAME, MAX_SPRITES, MAX_SPRITE_CELLS, MAX_SPRITE_CELL_PX } from "./sprite-binding.js";

/** The plain look's format; a look with only this is the plain render. */
export const LOOK_FORMAT = "look-gl/0.1";
/** The format that adds the pixel grid keys. */
export const LOOK_FORMAT_GRID = "look-gl/0.2";
/** The format that adds light, the palette snap and bloom.land. */
export const LOOK_FORMAT_PIXEL = "look-gl/0.3";
/** The format that adds sprite atlases. */
export const LOOK_FORMAT_SPRITE = "look-gl/0.4";
export const LOOK_FORMATS = [LOOK_FORMAT, LOOK_FORMAT_GRID, LOOK_FORMAT_PIXEL, LOOK_FORMAT_SPRITE];

/** The views a still can show instead of the final frame (see `flatshade-gl still --view`). */
export const VIEWS = ["final", "colour", "light", "emit", "depth", "ids", "presnap"];

/** Thrown by validateLook; `problems` is a list of { pointer, message }. */
export class LookError extends Error {
  constructor(problems) {
    super(problems.map((p) => `${p.pointer || "/"}: ${p.message}`).join("\n"));
    this.name = "LookError";
    this.problems = problems;
  }
}

const HEX = /^#[0-9a-fA-F]{6}$/;
const SHA256 = /^[0-9a-f]{64}$/;

/** A field spec: `kind` picks the check, the rest are its limits. */
const num = (min, max, dflt, extra = {}) => ({ kind: "number", min, max, dflt, ...extra });
const int = (min, max, dflt) => ({ kind: "integer", min, max, dflt });

const flag = (dflt) => ({ kind: "boolean", dflt });
const text = (pattern, what, extra = {}) => ({ kind: "text", pattern, what, ...extra });

const SECTIONS_0_1 = {
  outline: {
    colour: { kind: "colour", dflt: null },
    px: num(0.5, 8, null),
    scale: num(0.05, 4, 1, { minExclusive: true }),
  },
  bloom: {
    threshold: num(0, 1, 0),
    strength: num(0, 4, 0.6),
    radius: num(0, 1, 0.5),
    levels: int(1, 8, 5),
  },
  grain: {
    amount: num(0, 0.5, 0.03),
    seed: int(0, 4294967295, 0),
  },
  haze: {
    colour: { kind: "colour", required: true },
    near: num(0, 1e6, 0),
    far: num(0, 1e6, undefined, { required: true, minExclusive: true }),
    strength: num(0, 1, 1),
  },
  grade: {
    curve: { kind: "curve", dflt: null },
    saturation: num(0, 4, 1),
  },
  vignette: {
    strength: num(0, 1, 0.3),
    radius: num(0, 2, 0.5),
    softness: num(0.01, 2, 0.6),
  },
  key: {
    direction: { kind: "direction", required: true },
    strength: num(-1, 1, 0.2),
  },
};

/** look-gl/0.2: every 0.1 section, the grid, and grain and vignette that may run after the upscale. */
const SECTIONS_0_2 = {
  ...SECTIONS_0_1,
  grain: { ...SECTIONS_0_1.grain, after_upscale: flag(false) },
  vignette: { ...SECTIONS_0_1.vignette, after_upscale: flag(false) },
  grid: {
    scale: { ...int(2, 8, undefined), required: true },
    snap: { kind: "enum", values: ["off", "group", "object"], dflt: "group" },
  },
};

/** look-gl/0.3: every 0.2 section, `bloom.land`, and the light and palette sections (checked by their own functions). */
const SECTIONS_0_3 = {
  ...SECTIONS_0_2,
  bloom: { ...SECTIONS_0_2.bloom, land: num(0, 1, 0) },
};

const LIGHT_FIELDS = {
  key: {
    direction: { kind: "direction3", required: true },
    strength: num(0, 4, 1),
    wrap: num(0, 1, 0),
  },
  points: {
    radius: num(0, 2, 0.2, { minExclusive: true }),
    strength: num(0, 8, 1),
    // stepped pools: the falloff rounded up to whole steps of 1 / steps; absent (null) is the smooth falloff
    steps: int(1, 8, null),
  },
  contact: {
    strength: num(0, 1, 0.5),
  },
};
const POINT_OVERRIDE_FIELDS = { radius: num(0, 2, null, { minExclusive: true }), strength: num(0, 8, null) };
const PALETTE_FIELDS = {
  lut: text(/^[^\0]+\.lut\.png$/, 'a file name ending in ".lut.png"', { required: true }),
  sha256: text(SHA256, "64 lower-case hex digits", { required: true }),
  dither: num(0, 1, 0),
  matrix: { kind: "enum", values: ["bayer4", "bayer8"], dflt: "bayer4" },
};
/** Sections of 0.3 that are not a flat list of fields; each has a function below. */
const CUSTOM_SECTIONS_0_3 = ["light", "palette"];
/** Sections 0.4 adds to 0.3. */
const CUSTOM_SECTIONS_0_4 = [...CUSTOM_SECTIONS_0_3, "sprites"];

/** One sprite's atlas: the image, its pixel hash (sprite-atlas-assets.js), the cell size and how many cells it holds. */
const SPRITE_FIELDS = {
  atlas: text(/^[^\0]+\.png$/, 'a file name ending in ".png"', { required: true }),
  sha256: text(SHA256, "64 lower-case hex digits", { required: true }),
  cell: { kind: "size2", required: true },
  count: { ...int(1, MAX_SPRITE_CELLS, undefined), required: true },
};

function checkField(spec, value, pointer, problems) {
  const bad = (message) => {
    problems.push({ pointer, message });
    return undefined;
  };
  switch (spec.kind) {
    case "number":
    case "integer": {
      if (typeof value !== "number" || !Number.isFinite(value)) return bad("expected a number");
      if (spec.kind === "integer" && !Number.isInteger(value)) return bad("expected a whole number");
      const below = spec.minExclusive ? value <= spec.min : value < spec.min;
      if (below || value > spec.max) {
        return bad(`expected ${spec.minExclusive ? "above" : "from"} ${spec.min}${spec.minExclusive ? "" : " to " + spec.max}, found ${value}`);
      }
      return value;
    }
    case "boolean":
      if (typeof value !== "boolean") return bad(`expected true or false, found ${JSON.stringify(value)}`);
      return value;
    case "enum":
      if (!spec.values.includes(value)) return bad(`expected one of ${spec.values.map((v) => JSON.stringify(v)).join(", ")}, found ${JSON.stringify(value)}`);
      return value;
    case "text":
      if (typeof value !== "string" || !spec.pattern.test(value)) return bad(`expected ${spec.what}, found ${JSON.stringify(value)}`);
      return value;
    case "size2":
      if (!Array.isArray(value) || value.length !== 2 || !value.every((n) => Number.isInteger(n) && n >= 1 && n <= MAX_SPRITE_CELL_PX)) {
        return bad(`expected [width, height], two whole numbers from 1 to ${MAX_SPRITE_CELL_PX}`);
      }
      return [value[0], value[1]];
    case "direction3":
      if (!Array.isArray(value) || value.length !== 3 || !value.every((n) => typeof n === "number" && Number.isFinite(n))) {
        return bad("expected [x, y, z], three numbers (y down, z toward the viewer)");
      }
      if (value[0] === 0 && value[1] === 0 && value[2] === 0) return bad("a direction cannot be [0, 0, 0]");
      return [value[0], value[1], value[2]];
    case "colour":
      if (typeof value !== "string" || !HEX.test(value)) return bad(`expected a colour like "#1a2b3c", found ${JSON.stringify(value)}`);
      return value.toLowerCase();
    case "direction":
      if (!Array.isArray(value) || value.length !== 2 || !value.every((n) => typeof n === "number" && Number.isFinite(n))) {
        return bad("expected [x, y], two numbers");
      }
      if (value[0] === 0 && value[1] === 0) return bad("a direction cannot be [0, 0]");
      return [value[0], value[1]];
    case "curve": {
      if (!Array.isArray(value) || value.length < 2 || value.length > 16) return bad("expected 2 to 16 points [x, y]");
      let last = -Infinity;
      for (let i = 0; i < value.length; i++) {
        const p = value[i];
        if (!Array.isArray(p) || p.length !== 2 || !p.every((n) => typeof n === "number" && n >= 0 && n <= 1)) {
          return bad(`point ${i} must be [x, y] with both from 0 to 1`);
        }
        if (p[0] <= last) return bad(`point ${i}: x must increase from one point to the next`);
        last = p[0];
      }
      return value.map((p) => [p[0], p[1]]);
    }
    default:
      throw new Error(`unknown field kind ${spec.kind}`);
  }
}

function isPlainObject(v) {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

/** A section of flat fields: unknown keys and bad values are problems; absent keys take their defaults. Null when it is not an object. */
function checkSection(pointer, fields, raw, problems) {
  if (!isPlainObject(raw)) {
    problems.push({ pointer, message: "expected an object" });
    return null;
  }
  for (const key of Object.keys(raw)) {
    if (!(key in fields)) problems.push({ pointer: `${pointer}/${key}`, message: `unknown key; allowed: ${Object.keys(fields).join(", ")}` });
  }
  const section = {};
  for (const [key, spec] of Object.entries(fields)) {
    if (key in raw) {
      section[key] = checkField(spec, raw[key], `${pointer}/${key}`, problems);
    } else if (spec.required) {
      problems.push({ pointer: `${pointer}/${key}`, message: "required" });
    } else {
      section[key] = spec.dflt;
    }
  }
  return section;
}

const MAX_AMBIENT_BANDS = 8;

/**
 * The `light` section (look-gl/0.3): `ambient` bands by depth, a `key` light, `points`, a luma `clamp`
 * and `contact` shade. Every part is optional; a part that is absent is null.
 */
function checkLight(raw, problems) {
  const at = "/light";
  if (!isPlainObject(raw)) {
    problems.push({ pointer: at, message: "expected an object" });
    return null;
  }
  const parts = ["ambient", "key", "points", "clamp", "contact"];
  for (const key of Object.keys(raw)) {
    if (!parts.includes(key)) problems.push({ pointer: `${at}/${key}`, message: `unknown key; allowed: ${parts.join(", ")}` });
  }
  const out = { ambient: null, key: null, points: null, clamp: null, contact: null };

  if ("ambient" in raw) {
    const list = raw.ambient;
    if (!Array.isArray(list) || list.length < 1 || list.length > MAX_AMBIENT_BANDS) {
      problems.push({ pointer: `${at}/ambient`, message: `expected 1 to ${MAX_AMBIENT_BANDS} bands [{ "to", "level", "tint" }]` });
    } else {
      const bandFields = { to: num(0, 1e6, undefined, { required: true, minExclusive: true }), level: { ...num(0, 1, undefined), required: true }, tint: { kind: "colour", dflt: "#ffffff" } };
      const bands = list.map((b, i) => checkSection(`${at}/ambient/${i}`, bandFields, b, problems));
      bands.forEach((b, i) => {
        if (b && i > 0 && bands[i - 1] && typeof b.to === "number" && typeof bands[i - 1].to === "number" && b.to <= bands[i - 1].to) {
          problems.push({ pointer: `${at}/ambient/${i}/to`, message: `must be above the band before it (${bands[i - 1].to}): bands run from near to far` });
        }
      });
      out.ambient = bands;
    }
  }
  if ("key" in raw) out.key = checkSection(`${at}/key`, LIGHT_FIELDS.key, raw.key, problems);
  if ("points" in raw) {
    const p = raw.points;
    if (!isPlainObject(p)) {
      problems.push({ pointer: `${at}/points`, message: "expected an object" });
    } else {
      const { overrides, ...flat } = p;
      out.points = checkSection(`${at}/points`, LIGHT_FIELDS.points, flat, problems);
      if (out.points) {
        out.points.overrides = {};
        if (overrides !== undefined && !isPlainObject(overrides)) {
          problems.push({ pointer: `${at}/points/overrides`, message: "expected an object of object ids to { radius, strength }" });
        } else {
          for (const [id, o] of Object.entries(overrides ?? {})) out.points.overrides[id] = checkSection(`${at}/points/overrides/${id}`, POINT_OVERRIDE_FIELDS, o, problems);
        }
      }
    }
  }
  if ("clamp" in raw) {
    out.clamp = checkField(num(0, 1, undefined, { minExclusive: true }), raw.clamp, `${at}/clamp`, problems) ?? null;
  }
  if ("contact" in raw) out.contact = checkSection(`${at}/contact`, LIGHT_FIELDS.contact, raw.contact, problems);
  return out;
}

/**
 * Checks a parsed look and returns it with every default filled in. A section that is absent
 * stays `null` (the pass is off); a section that is present, even `{}`, is on.
 * Throws LookError listing every problem found.
 *
 * With `grid` the scene is drawn at the frame size divided by `grid.scale`, one sample per pixel,
 * so `ssaa` must be absent or 1 (it is then 1). Whether the scale divides the frame is checked when
 * the frame size is known (`gridProblems`).
 */
export function validateLook(look) {
  const problems = [];
  if (!isPlainObject(look)) throw new LookError([{ pointer: "", message: "a look is a JSON object" }]);
  const format = LOOK_FORMATS.includes(look.format) ? look.format : LOOK_FORMAT;
  const sections = { [LOOK_FORMAT]: SECTIONS_0_1, [LOOK_FORMAT_GRID]: SECTIONS_0_2, [LOOK_FORMAT_PIXEL]: SECTIONS_0_3, [LOOK_FORMAT_SPRITE]: SECTIONS_0_3 }[format];
  const out = { format, ssaa: 2, grid: null };

  const custom = { [LOOK_FORMAT_PIXEL]: CUSTOM_SECTIONS_0_3, [LOOK_FORMAT_SPRITE]: CUSTOM_SECTIONS_0_4 }[format] ?? [];
  const known = new Set(["format", "ssaa", ...Object.keys(sections), ...custom]);
  for (const key of Object.keys(look)) {
    if (!known.has(key)) {
      let hint = "";
      if (CUSTOM_SECTIONS_0_3.includes(key)) hint = ` (${key} needs "${LOOK_FORMAT_PIXEL}")`;
      else if (key === "sprites") hint = ` (sprites needs "${LOOK_FORMAT_SPRITE}")`;
      else if (key in SECTIONS_0_2 && !(key in SECTIONS_0_1)) hint = ` (${key} needs "${LOOK_FORMAT_GRID}")`;
      problems.push({ pointer: `/${key}`, message: `unknown key${hint}; allowed: ${[...known].join(", ")}` });
    }
  }
  if (!LOOK_FORMATS.includes(look.format)) {
    problems.push({ pointer: "/format", message: `expected ${LOOK_FORMATS.map((f) => `"${f}"`).join(" or ")}, found ${JSON.stringify(look.format)}` });
  }
  if ("ssaa" in look) {
    const v = checkField(int(1, 4, 2), look.ssaa, "/ssaa", problems);
    if (v !== undefined) out.ssaa = v;
  }

  for (const [name, fields] of Object.entries(sections)) {
    out[name] = name in look ? checkSection(`/${name}`, fields, look[name], problems) : null;
  }
  out.light = null;
  out.palette = null;
  out.sprites = null;
  if (format === LOOK_FORMAT_PIXEL || format === LOOK_FORMAT_SPRITE) {
    if ("light" in look) out.light = checkLight(look.light, problems);
    if ("palette" in look) out.palette = checkSection("/palette", PALETTE_FIELDS, look.palette, problems);
  }
  if (format === LOOK_FORMAT_SPRITE && "sprites" in look) out.sprites = checkSprites(look.sprites, problems);
  if (out.haze && typeof out.haze.far === "number" && out.haze.far <= out.haze.near) {
    problems.push({ pointer: "/haze/far", message: `must be above near (${out.haze.near})` });
  }
  if (out.grid) {
    if ("ssaa" in look && look.ssaa !== 1) problems.push({ pointer: "/ssaa", message: "must be 1 or absent with grid: the grid draws one sample per pixel" });
    out.ssaa = 1;
  }
  if (out.palette && !out.grid) problems.push({ pointer: "/palette", message: "needs grid: the snap and its dither matrix work on the art pixels" });
  for (const name of ["grain", "vignette"]) {
    if (out[name]?.after_upscale && !out.grid) problems.push({ pointer: `/${name}/after_upscale`, message: "only with grid" });
  }
  if (problems.length) throw new LookError(problems);
  return out;
}

/**
 * The `sprites` section (look-gl/0.4): { name: { atlas, sha256, cell: [w, h], count } }, 1 to MAX_SPRITES names of
 * SPRITE_NAME. The atlas holds `count` cells of w x h pixels, row-major; its size is checked when it is read.
 */
function checkSprites(raw, problems) {
  if (!isPlainObject(raw)) {
    problems.push({ pointer: "/sprites", message: "expected an object" });
    return null;
  }
  const names = Object.keys(raw);
  if (names.length < 1 || names.length > MAX_SPRITES) {
    problems.push({ pointer: "/sprites", message: `expected 1 to ${MAX_SPRITES} sprites, found ${names.length}` });
  }
  const out = {};
  for (const name of names.sort()) {
    if (!SPRITE_NAME.test(name)) {
      problems.push({ pointer: `/sprites/${name}`, message: `a sprite name is 1 to 24 of a-z, 0-9 and _ (${SPRITE_NAME})` });
      continue;
    }
    out[name] = checkSection(`/sprites/${name}`, SPRITE_FIELDS, raw[name], problems);
  }
  return out;
}

/**
 * The problems of a valid look's grid at an output frame size: the scale must divide both sides.
 * An empty list when the look has no grid.
 */
export function gridProblems(look, width, height) {
  if (!look.grid) return [];
  const n = look.grid.scale;
  if (width % n === 0 && height % n === 0) return [];
  return [{ pointer: "/grid/scale", message: `${n} does not divide the frame size ${width}x${height}` }];
}
