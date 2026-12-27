import { scene3d, group3d, box3d, plane3d, cylinder3d, text3d, group, column, row, rect, ellipse, text,
  keys, spring, progress, mix, ease } from "uncut";

const MESSAGES = [
  { from: "Nina", said: "The trailer is up", at: 1.0 },
  { from: "Omar", said: "Watching it now", at: 1.5 },
  { from: "Nina", said: "Tell me what you think", at: 2.0 },
];

const message = (t, { from, said, at }, i) => {
  const mine = from === "Omar";
  return group({ x: mine ? 500 : 40, y: 250 + 190 * i, anchor: mine ? "top-right" : "top-left", w: 400, h: 150,
    scale: spring(t - at, "spring.land"), opacity: progress(t, at, 0.15) }, [
    rect({ w: 400, h: 150, radius: 36, fill: mine ? "#2f7cf6" : "#e9ebef" }),
    text({ x: 32, y: 30, text: from, size: 28, weight: 600, color: mine ? "#cfe2ff" : "#7b818c" }),
    text({ x: 32, y: 74, text: said, size: 34, weight: 500, color: mine ? "#ffffff" : "#14171c" }),
  ]);
};

const screen = (t) =>
  group({ w: 540, h: 1170 }, [
    rect({ w: 540, h: 1170, fill: "#f8f9fb" }),
    row({ x: 40, y: 90, gap: 20, align: "center" }, [
      ellipse({ w: 84, h: 84, fill: { linear: 160, stops: ["#ffb26b", "#ff5e7e"] } }),
      column({ gap: 2 }, [
        text({ text: "Film crew", size: 40, weight: 700, color: "#14171c" }),
        text({ text: "3 members", size: 26, color: "#7b818c" }),
      ]),
    ]),
    MESSAGES.map((one, i) => message(t, one, i)),
    rect({ x: 190, y: 1140, w: 160, h: 8, radius: 4, fill: "#14171c" }),
  ]);

export default function render(t, { width: W, height: H }) {
  const camera = keys(t, [
    { at: 0, position: [-3.2, 1.6, 7.4], target: [0, 0, 0], fov: 32 },
    { at: 2.4, position: [1.2, 0.3, 6.6], target: [0.9, 0, 0], fov: 32 },
  ], ease.glide);
  const land = spring(t - 0.1, "spring.land");
  const words = spring(t - 1.2, "spring.settle");
  return [
    rect({ w: W, h: H, fill: { radial: [0.45, 0.4], stops: ["#e8ecf3", "#b9c3d3"] } }),
    scene3d({ w: W, h: H, camera, lights: [
      { type: "directional", position: [3, 5, 6], intensity: 2.2, shadow: true },
    ] }, [
      plane3d({ position: [0, 0, -0.9], size: [40, 24], material: { color: "#c3ccda", roughness: 0.9 } }),
      group3d({ position: [0, mix(-5, 0, land), 0], rotation: [0, mix(-120, -14, land), 0] }, [
        box3d({ size: [1.62, 3.4, 0.17], radius: 0.24, material: { color: "#1b1c1f", metalness: 0.9, roughness: 0.28 } }),
        plane3d({ position: [0, 0, 0.0865], size: [1.5, 3.25], radius: 0.18, material: { unlit: true, map: screen(t) } }),
        cylinder3d({ position: [0, 1.48, 0.088], rotation: [90, 0, 0], radius: 0.055, height: 0.004, material: { color: "#08090a", roughness: 0.2 } }),
        box3d({ position: [0.82, 0.6, 0], size: [0.03, 0.4, 0.06], radius: 0.012, material: { color: "#2a2b2f", metalness: 0.9, roughness: 0.3 } }),
      ]),
      text3d({ text: "Group chats,\nfinally calm", weight: 800, size: 0.42, lineHeight: 1.05, depth: 0.14, bevel: 0.012,
        position: [mix(4.4, 2.5, words), 0.2, 0], rotation: [0, mix(40, -8, words), 0], opacity: progress(t, 1.2, 0.3),
        material: { color: "#22252b", roughness: 0.35 } }),
    ]),
  ];
}
