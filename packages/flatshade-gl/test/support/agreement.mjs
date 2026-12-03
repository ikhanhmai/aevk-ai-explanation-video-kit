// Share of pixels where two id images name the same entity, with two kinds of pixel left out:
//
//   - pixels of text entities (labels and captions), which the CPU renderer draws and the GPU never does;
//   - pixels where the GL top face is an overlay one (a decal without an outline, or a translucent
//     object) and the CPU names the background or another overlay entity. The CPU keeps only the last
//     overlay in file order at a pixel and then looks through it when it is under half opaque; the GL
//     export blends every overlay, so the two name different owners of a stack made only of overlays.
//     A pixel where the CPU names an opaque object is always counted.
export function overlayEntityValues(sceneJson) {
  const values = new Set();
  sceneJson.objects.forEach((o, i) => {
    if (o.type === "label") return;
    if (o.outline === false || (o.opacity ?? 1) < 1) values.add(i + 1);
  });
  return values;
}

export function idAgreement(cpuIds, glIds, entities, overlayValues = new Set()) {
  const text = new Set(entities.filter((e) => e.kind === "label" || e.kind === "captions").map((e) => e.value));
  let counted = 0;
  let equal = 0;
  let overlayOnly = 0;
  for (let i = 0; i < cpuIds.length; i++) {
    const cpu = cpuIds[i];
    const gl = glIds[i];
    if (text.has(cpu)) continue;
    if (cpu !== gl && overlayValues.has(gl) && (cpu === 0 || overlayValues.has(cpu))) {
      overlayOnly += 1;
      continue;
    }
    counted += 1;
    if (cpu === gl) equal += 1;
  }
  return { counted, equal, overlayOnly, percent: (100 * equal) / counted };
}
