// How many objects the GPU player holds, and the refusal of a scene that has more. Pure functions with no Node or
// browser APIs, so the page and the Node side share them.
//
// The player keeps one row per entity (a scene object, or the captions) in a data texture of a fixed size, created
// when the scene loads (page/scene-geometry-buffers.js). Every frame carries every object of the scene, so the
// count is known at load: a scene with more objects than the table holds is refused there, before a frame is drawn,
// with the count and the limit. The other capacities (triangles, faces, gradients) depend on the frame and are
// checked when it is drawn; their message names the count and the limit too (`TOO_HEAVY`).

/** The most entities the player holds: a scene's objects, and one more for the captions when it has any. */
export const MAX_OBJECTS = 1 << 14;

/** The diagnostic code of a scene with more objects than the player holds. */
export const SCENE_TOO_HEAVY = "FSGL0001";

/** The page's refusal of a frame over one of its capacities (page/scene-geometry-buffers.js, `tooMany`). */
export const TOO_HEAVY = /the frame has \d+ [a-z]+; the player holds at most \d+/;

/** The one-line refusal of a scene with `count` entities. */
export function sceneSizeMessage(count) {
  return `the scene has ${count} objects; the GL player holds at most ${MAX_OBJECTS}`;
}

/**
 * The problems of a scene's entity table (the `entities` of the frame tables): none when it fits, else one diagnostic
 * in flatshade's shape (`code`, `severity`, `pointer`, `found`, `expected`, `hint`) naming the count and the limit.
 */
export function sceneSizeProblems(entities) {
  const count = entities.length;
  if (count <= MAX_OBJECTS) return [];
  const captions = entities.some((e) => e.kind === "captions");
  return [{
    code: SCENE_TOO_HEAVY,
    severity: "error",
    pointer: "/objects",
    found: `${count} objects${captions ? " (the captions count as one)" : ""}`,
    expected: `at most ${MAX_OBJECTS}, the most objects the GL player holds`,
    hint: `leave out ${count - MAX_OBJECTS} or more: objects that are never on screen, or split the scene`,
  }];
}
