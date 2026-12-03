// A 1920x1080 scene of 400 animated objects that uses every 0.1 key: gradients, emit, soft and
// per-object outlines. Used for the cost of a full look and for the buffer capacity.
const octagon = (r) =>
  Array.from({ length: 8 }, (_, k) => [
    Math.round(r * Math.cos((k * Math.PI) / 4) * 100) / 100,
    Math.round(r * Math.sin((k * Math.PI) / 4) * 100) / 100,
  ]);

export function scene400() {
  const objects = [
    {
      id: "sky", type: "polygon", z: -30, outline: false,
      profile: [[-120, -60], [120, -60], [120, 80], [-120, 80]],
      fill: { linear: { from: [0, -60], to: [0, 80] }, stops: [[0, "#1d2b64"], [0.5, "#7b4397"], [1, "#f8b595"]] },
    },
  ];
  const timeline = [];
  const cols = 20;
  for (let i = 0; i < 399; i++) {
    const x = ((i % cols) - cols / 2) * 3.2;
    const y = (Math.floor(i / cols) - 10) * 2.4;
    const move = (p) => p.map(([a, b]) => [a + x, b + y]);
    const id = `o${i}`;
    if (i < 280) {
      const o = { id, type: "prism", z: [-(i % 7), -(i % 7) - 1.5], profile: move(octagon(1.0)), sideFill: "#2c6f9e" };
      if (i % 3 === 0) {
        o.fill = { radial: { center: [x, y], radius: 1.2 }, stops: [[0, "#fff3b0"], [1, "#e4572e"]] };
      } else {
        o.fill = "#4aa3df";
        timeline.push({ do: "tween", target: id, prop: "fill", to: "#ffb347", at: (i % 10) * 0.2, dur: 1.5 });
      }
      if (i % 4 === 0) o.emit = 0.6;
      if (i % 5 === 0) o.outline = { color: "#10142e", px: 3 };
      objects.push(o);
      timeline.push({ do: "morph-profile", target: id, to: move(octagon(1.3)), at: (i % 10) * 0.2, dur: 1.5 });
    } else if (i < 360) {
      const o = { id, type: "cylinder", base: [x, y, -(i % 5)], radiusTop: 0.5, radiusBottom: 0.9, height: 1.5, segments: 16, fill: "#8ecae6", emit: 0.5 };
      if (i % 2 === 0) o.soft = 3 + (i % 4);
      objects.push(o);
      timeline.push({ do: "tween", target: id, prop: "height", to: 2.5, at: (i % 8) * 0.25, dur: 1.2 });
    } else {
      objects.push({
        id, type: "arrow", z: 0.5, from: [x - 1, y], to: [x + 1, y + 0.5], width: 0.3, headWidth: 0.8, headLength: 0.7,
        fill: { linear: { from: [x - 1, y], to: [x + 1, y + 0.5] }, stops: [[0, "#ff5f6d"], [1, "#ffc371"]] },
      });
      timeline.push({ do: "grow-arrow", target: id, at: (i % 6) * 0.3, dur: 0.6 });
    }
  }
  timeline.push({ do: "camera-move", to: { position: [6, 4, 70] }, at: 0.5, dur: 3 });
  return JSON.stringify({
    format: "flatshade/0.1",
    meta: { width: 1920, height: 1080, duration: 4, fps: 30 },
    style: { background: "#10142e", outline: { color: "#0b0d22", px: 2 } },
    camera: { fov: 40, position: [0, 0, 60], target: [0, 0, 0], near: 1, far: 300 },
    objects,
    timeline,
  });
}
