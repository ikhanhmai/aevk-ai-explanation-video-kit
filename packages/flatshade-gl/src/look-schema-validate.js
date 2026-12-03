// Strict validation of a look-gl/0.1 file. Pure functions with no Node or browser APIs, so the CLI
// and the page run the same code.
//
// A look says which shader passes run and with what numbers. Every key is optional; a pass whose key
// is absent is off, and a look with nothing but `format` renders the plain scene. Unknown keys, bad
// colours and out-of-range numbers are errors that name the JSON pointer of the key.

export const LOOK_FORMAT = "look-gl/0.1";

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

const SECTIONS = {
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
 */
export function validateLook(look) {
  const problems = [];
  const out = { format: LOOK_FORMAT, ssaa: 2 };
  if (!isPlainObject(look)) throw new LookError([{ pointer: "", message: "a look is a JSON object" }]);

  const known = new Set(["format", "ssaa", ...Object.keys(SECTIONS)]);
  for (const key of Object.keys(look)) {
    if (!known.has(key)) problems.push({ pointer: `/${key}`, message: `unknown key; allowed: ${[...known].join(", ")}` });
  }
  if (look.format !== LOOK_FORMAT) {
    problems.push({ pointer: "/format", message: `expected "${LOOK_FORMAT}", found ${JSON.stringify(look.format)}` });
  }
  if ("ssaa" in look) {
    const v = checkField(int(1, 4, 2), look.ssaa, "/ssaa", problems);
    if (v !== undefined) out.ssaa = v;
  }

  for (const [name, fields] of Object.entries(SECTIONS)) {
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
  if (problems.length) throw new LookError(problems);
  return out;
}
