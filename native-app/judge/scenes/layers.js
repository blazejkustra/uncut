import { column, ellipse, group, rect, row, svg, text, progress, ease } from "uncut";

const LEAF = `<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><path d="M4 20C4 9 11 4 21 3c0 11-6 17-15 16" fill="none" stroke="black" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M4 21C7 15 11 11 15 9" fill="none" stroke="black" stroke-width="2.4" stroke-linecap="round"/></svg>`;
const modes = ["multiply", "screen", "overlay", "difference", "soft-light", "add"];

export default function render(t, { width, height }) {
  const p = progress(t, 0, 1.2, ease.inOut);
  return [
    rect({ w: width, h: height, fill: { conic: 40, stops: ["#1e6b52", "#e7c65a", "#d9583b", "#1e6b52"] } }),
    group({ x: 100, y: 90, w: 820, h: 400, mask: text({ x: 410, y: 200, anchor: "center", text: "MASK", size: 300, weight: 900 }) }, [
      rect({ w: 820, h: 400, fill: "#ffffff" }),
      ellipse({ x: -200 + 1000 * p, y: 200, anchor: "center", w: 460, h: 460, fill: { radial: [0.5, 0.5], stops: ["#2f6bff", "#2f6bff00"] } }),
    ]),
    row({ x: 1010, y: 90, w: 810, gap: 30, wrap: true }, modes.map((blend) =>
      rect({ w: 250, h: 185, radius: 24, fill: "#7a8fd6", blend }))),
    column({ x: 100, y: 580, w: 820, h: 400, padding: 48, gap: 18, radius: 36, fill: "#ffffff33", stroke: { width: 2, color: "#ffffff80" }, backdropBlur: 40, justify: "center" }, [
      row({ gap: 24, align: "center" }, [svg({ src: LEAF, w: 72, h: 72, tint: "#ffffff" }), text({ text: "Frosted card", size: 64, weight: 700 })]),
      text({ text: "Rows, columns, a tinted drawing and what is behind the box, blurred.", size: 38, w: 720, lineHeight: 1.35 }),
    ]),
    group({ x: 1010, y: 580, w: 810, h: 400, clip: { radius: 200 } }, [
      rect({ w: 810, h: 400, fill: "#14110f" }),
      text({ x: 405, y: 200, anchor: "center", text: "blur", size: 220, weight: 800, blur: 30 * (1 - p), skewX: 12 }),
    ]),
  ];
}
