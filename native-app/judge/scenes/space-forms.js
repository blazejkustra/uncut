import { scene3d, group3d, box3d, plane3d, sphere3d, cylinder3d, ring3d, path3d, rect, group, text } from "uncut";

const STAR = "M50 0L61 35H98L68 57L79 91L50 70L21 91L32 57L2 35H39Z";
const FRAME = "M20 0H80A20 20 0 0 1 100 20V80A20 20 0 0 1 80 100H20A20 20 0 0 1 0 80V20A20 20 0 0 1 20 0Z M30 30V70H70V30Z";

const label = group({ w: 800, h: 200 }, [
  rect({ w: 800, h: 200, fill: "#f2f1ee" }),
  Array.from({ length: 10 }, (_, i) => rect({ x: 80 * i, w: 40, h: 200, fill: "#d9512c" })),
  rect({ y: 60, w: 800, h: 80, fill: "#f2f1ee" }),
  Array.from({ length: 4 }, (_, i) => text({ x: 100 + 200 * i, y: 100, anchor: "center", text: "PEACH", size: 58, weight: 800, color: "#1d1d1f" })),
]);

export default function render(t, { width: W, height: H }) {
  const turn = 60 * t;
  const gold = { color: "#e2a93b", metalness: 1, roughness: 0.25 };
  return [
    rect({ w: W, h: H, fill: "#27303b" }),
    scene3d({ w: W, h: H, camera: { position: [0, 2.2, 10], target: [0, 0, 0], fov: 32 }, lights: [
      { type: "directional", position: [-4, 7, 5], intensity: 2.4, shadow: true },
      { type: "point", position: [3, 1, 3], intensity: 6, color: "#ffb37a" },
    ] }, [
      plane3d({ position: [0, -1.6, 0], rotation: [-90, 0, 0], size: [60, 60], material: { color: "#3a4654", roughness: 0.85 } }),
      group3d({ position: [-3.4, 0.9, 0], rotation: [0, turn, 0] }, [
        path3d({ d: STAR, size: [1.6, 1.6], depth: 0.35, bevel: 0.06, material: gold }),
      ]),
      path3d({ d: FRAME, position: [-1.1, 1, 0], rotation: [0, 30 - turn / 3, 0], size: [1.4, 1.4], depth: 0.4, bevel: 0.05, material: { color: "#4fb286", roughness: 0.4 } }),
      ring3d({ position: [1.2, 1, 0], rotation: [50, turn, 0], radius: 0.6, tube: 0.18, material: { color: "#f4f4f2", metalness: 1, roughness: 0.12 } }),
      sphere3d({ position: [3.4, 1, 0], radius: 0.7, material: { color: "#c33d4e", roughness: 0.15 } }),
      cylinder3d({ position: [-2.6, -0.9, 0.6], rotation: [0, turn, 0], radius: 0.55, height: 1.4, bevel: 0.05, material: { map: label, roughness: 0.35 } }),
      cylinder3d({ position: [-0.6, -0.95, 0.8], radius: [0, 0.6], height: 1.3, material: { color: "#efe6d2", roughness: 0.6 } }),
      box3d({ position: [1.2, -1, 0.8], rotation: [0, 25 + turn / 2, 0], size: [1.2, 1.2, 1.2], radius: 0.14, material: { color: "#5b7cfa", roughness: 0.3 } }),
      box3d({ position: [3, -1, 0.8], rotation: [0, -20, 0], size: [1.2, 1.2, 1.2], radius: 0.14, opacity: 0.45, material: { color: "#8fd3ff", roughness: 0.1 } }),
    ]),
  ];
}
