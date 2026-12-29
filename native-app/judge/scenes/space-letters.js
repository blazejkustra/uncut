import { scene3d, plane3d, text3d, rect, keys, spring, progress, mix, ease } from "uncut";

export default function render(t, { width: W, height: H }) {
  const camera = keys(t, [
    { at: 0, position: [-2.4, -0.6, 6.4], target: [0, 0, 0], fov: 32 },
    { at: 2, position: [0.6, 0.4, 7.6], target: [0, 0, 0], fov: 32 },
  ], ease.glide);
  return [
    rect({ w: W, h: H, fill: "#0e3a3f" }),
    scene3d({ w: W, h: H, camera, lights: [
      { type: "directional", position: [-3, 5, 6], intensity: 2.4, shadow: true },
    ] }, [
      plane3d({ position: [0, 0, -0.7], size: [40, 24], material: { color: "#0e3a3f", roughness: 0.9 } }),
      text3d({ text: "Velmora&Søn", weight: 700, size: 1.05, depth: 0.24, bevel: 0.02, position: [0, 0.35, 0],
        material: { color: "#f1ede2", roughness: 0.32 },
        chars: (i, letter, count) => {
          const p = spring(t - 0.2 - 0.07 * i, "spring.land");
          return { position: [0, mix(-0.9, 0, p), mix(-1.2, 0, p)], rotation: [mix(-90, 0, p), 0, 0], scale: mix(0.4, 1, p),
            opacity: progress(t, 0.2 + 0.07 * i, 0.2), color: letter === "&" ? "#c6f24e" : undefined };
        } }),
      text3d({ text: [{ text: "since " }, { text: "1954", color: "#c6f24e" }], font: "JetBrains Mono", weight: 500, size: 0.34, depth: 0.05,
        letterSpacing: 0.08, position: [0, -0.75, 0], opacity: progress(t, 1.4, 0.5), material: { color: "#f1ede2" } }),
    ]),
  ];
}
