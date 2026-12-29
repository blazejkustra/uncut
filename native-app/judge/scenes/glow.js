import { arc, path, rect, text, progress, ease } from "uncut";

const BOLT = "M150 0L20 190H120L80 360L250 140H140Z";

export default function render(t, { width, height }) {
  const flicker = t < 0.5 ? 0.35 + 0.65 * Math.abs(Math.sin(t * 23)) : 1;
  const neon = (color, strength) => ({ blur: 70, color, strength: strength * flicker });
  return [
    rect({ w: width, h: height, fill: "#0b0a12" }),
    text({ id: "sign", name: "Sign", x: 1260, y: height / 2, anchor: "center", text: "OPEN LATE", size: 190, weight: 700, color: "#ffe9f2", glow: neon("#ff2e88", 1.4), opacity: flicker }),
    path({ id: "bolt", name: "Bolt", x: 420, y: height / 2, w: 270, h: 360, anchor: "center", d: BOLT, stroke: { width: 14, color: "#eafcff", cap: "round" }, glow: neon("#21d4fd", 1.6), trim: [0, progress(t, 0, 0.8, ease.inOut)] }),
    arc({ x: 420, y: height / 2, r: 300, inner: 288, from: -60, to: -60 + 330 * progress(t, 0.2, 1, ease.out), radius: 6, fill: "#eafcff", glow: { blur: 60, strength: 1 } }),
  ];
}
