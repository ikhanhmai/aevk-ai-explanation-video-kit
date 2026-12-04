// Strict validation of a look-gl/0.1 or look-gl/0.2 file. Pure functions with no Node or browser
// APIs, so the CLI and the page run the same code.
//
// A look says which shader passes run and with what numbers. Every key is optional; a pass whose key
// is absent is off, and a look with nothing but `format` renders the plain scene. Unknown keys, bad
// colours and out-of-range numbers are errors that name the JSON pointer of the key.
//
// look-gl/0.2 is 0.1 plus optional keys for a coarse pixel grid: `grid`, and `after_upscale` in
// `grain` and `vignette`. A 0.1 look renders as before, and those keys in a look that says 0.1 are
// refused, as flatshade does for a scene: an old file cannot drift into new meaning.

/** The plain look's format; a look with only this is the plain render. */
export const LOOK_FORMAT = "look-gl/0.1";
/** The format that adds the pixel grid keys. */
export const LOOK_FORMAT_GRID = "look-gl/0.2";
export const LOOK_FORMATS = [LOOK_FORMAT, LOOK_FORMAT_GRID];

/** Thrown by validateLook; `problems` is a list of { pointer, message }. */
export class LookError extends Error {
  constructor(problems) {
    super(problems.map((p) => `${p.pointer || "/"}: ${p.message}`).join("\n"));
    this.name = "LookError";
    this.problems = problems;
  }
}

const HEX = /^#[0-9a-fA-F]{6}$/;

/** A field spec: `kind` picks the check, the rest are its limits. */
const num = (min, max, dflt, extra = {}) => ({ kind: "number", min, max, dflt, ...extra });
const int = (min, max, dflt) => ({ kind: "integer", min, max, dflt });

const flag = (dflt) => ({ kind: "boolean", dflt });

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
  const sections = format === LOOK_FORMAT_GRID ? SECTIONS_0_2 : SECTIONS_0_1;
  const out = { format, ssaa: 2, grid: null };

  const known = new Set(["format", "ssaa", ...Object.keys(sections)]);
  for (const key of Object.keys(look)) {
    if (!known.has(key)) {
      const hint = key in SECTIONS_0_2 ? ` (${key} needs "${LOOK_FORMAT_GRID}")` : "";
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
    if (!(name in look)) {
      out[name] = null;
      continue;
    }
    const raw = look[name];
    if (!isPlainObject(raw)) {
      problems.push({ pointer: `/${name}`, message: "expected an object" });
      out[name] = null;
      continue;
    }
    for (const key of Object.keys(raw)) {
      if (!(key in fields)) {
        problems.push({ pointer: `/${name}/${key}`, message: `unknown key; allowed: ${Object.keys(fields).join(", ")}` });
      }
    }
    const section = {};
    for (const [key, spec] of Object.entries(fields)) {
      if (key in raw) {
        section[key] = checkField(spec, raw[key], `/${name}/${key}`, problems);
      } else if (spec.required) {
        problems.push({ pointer: `/${name}/${key}`, message: "required" });
      } else {
        section[key] = spec.dflt;
      }
    }
    out[name] = section;
  }
  if (out.haze && typeof out.haze.far === "number" && out.haze.far <= out.haze.near) {
    problems.push({ pointer: "/haze/far", message: `must be above near (${out.haze.near})` });
  }
  if (out.grid) {
    if ("ssaa" in look && look.ssaa !== 1) problems.push({ pointer: "/ssaa", message: "must be 1 or absent with grid: the grid draws one sample per pixel" });
    out.ssaa = 1;
  }
  for (const name of ["grain", "vignette"]) {
    if (out[name]?.after_upscale && !out.grid) problems.push({ pointer: `/${name}/after_upscale`, message: "only with grid" });
  }
  if (problems.length) throw new LookError(problems);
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
