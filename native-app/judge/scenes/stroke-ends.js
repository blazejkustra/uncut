import { path, rect, text, progress } from "uncut";

const caps = ["butt", "round", "square"];

export default function render(t, { width, height }) {
  const p = progress(t, 0, 1);
  return [
    rect({ w: width, h: height, fill: "#ffffff" }),
    ...caps.flatMap((cap, i) => {
      const y = 200 + i * 310;
      const stroke = { width: 60, color: "#243b6b", cap };
      return [
        text({ x: 120, y, anchor: "left", text: cap, size: 56, weight: 600, color: "#243b6b" }),
        path({ d: `M480 ${y}H900`, stroke, trim: [0, p] }),
        path({ d: `M1060 ${y - 70}L1170 ${y + 70}L1280 ${y - 70}`, stroke: { ...stroke, width: 40 } }),
        path({ d: `M1420 ${y}H1840`, stroke: { ...stroke, width: 30 }, dash: [40, 60] }),
        path({ d: `M480 ${y - 60}V${y + 60}M900 ${y - 60}V${y + 60}`, stroke: { width: 2, color: "#e0442e" } }),
      ];
    }),
  ];
}
