import { arc, rect, text, progress, spring, ease, countUp } from "uncut";

const shares = [["Travel", 0.42, "#2f6bff"], ["Gear", 0.31, "#ff9f45"], ["Food", 0.17, "#26a86b"], ["Other", 0.1, "#b7b2a6"]];

export default function render(t, { width, height }) {
  const p = progress(t, 0.1, 1.2, ease.inOut);
  let from = 0;
  const pieces = shares.map(([label, share, fill], i) => {
    const [start, end] = [from * 360 * p, (from + share) * 360 * p];
    from += share;
    const push = 18 * spring(t - 1.3 - 0.06 * i, "spring.land") * (i === 0 ? 1 : 0);
    const middle = (((start + end) / 2) * Math.PI) / 180;
    return arc({ id: label, name: label, x: 500 + push * Math.sin(middle), y: height / 2 - push * Math.cos(middle), r: 360, inner: 210, from: start + 0.8, to: Math.max(start + 0.8, end - 0.8), radius: 16, fill });
  });
  return [
    rect({ w: width, h: height, fill: "#f7f5f0" }),
    ...pieces,
    text({ x: 500, y: height / 2, anchor: "center", text: `€${countUp(3840, t, { start: 0.1 })}`, size: 88, weight: 800, color: "#1b1a17" }),
    ...shares.flatMap(([label, share, fill], i) => [
      arc({ x: 1000, y: 330 + i * 140, r: 26, to: 270, fill }),
      text({ x: 1050, y: 330 + i * 140, anchor: "left", text: `${label}  ${Math.round(share * 100)}%`, size: 52, weight: 500, color: "#1b1a17", opacity: progress(t, 0.5 + 0.1 * i, 0.4) }),
    ]),
    arc({ x: 1620, y: height / 2, r: 150, from: -120, to: 120, stroke: { width: 26, color: "#1b1a1720", cap: "round" } }),
    arc({ x: 1620, y: height / 2, r: 150, from: -120, to: -120 + 240 * 0.72 * p, stroke: { width: 26, color: { linear: 90, stops: ["#2f6bff", "#26a86b"] }, cap: "round" } }),
  ];
}
