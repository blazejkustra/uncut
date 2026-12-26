import { group, path, rect, text, progress, spring, ease, countUp } from "uncut";

export const props = {
  title: "Export time of a 10 minute film",
  bars: [["2022", 412], ["2023", 335], ["2024", 218], ["2025", 126], ["2026", 48]],
  unit: "s",
};

export default function render(t, { width, height, props }) {
  const [left, bottom, tall, step] = [220, height - 200, 600, 310];
  const most = Math.max(...props.bars.map(([, value]) => value));
  const lines = [0, 100, 200, 300, 400];
  const y = (value) => bottom - (value / most) * tall;
  return [
    rect({ w: width, h: height, fill: "#f5f3ee" }),
    text({ x: left - 100, y: 60, text: props.title, size: 64, weight: 700, color: "#1b1a17", letterSpacing: -0.02 }),
    group({ opacity: progress(t, 0, 0.4) }, lines.flatMap((value) => [
      path({ d: `M${left - 20} ${y(value)}H${width - 120}`, stroke: { width: 2, color: "#1b1a1720" } }),
      text({ x: left - 44, y: y(value), anchor: "right", text: String(value), size: 28, color: "#6d6a62" }),
    ])),
    ...props.bars.map(([label, value], i) => {
      const grown = Math.min(1, spring(t - 0.2 - 0.12 * i));
      const h = (value / most) * tall * grown;
      const x = left + 40 + i * step;
      const isLast = i === props.bars.length - 1;
      return group({ id: `bar-${label}`, name: `Bar ${label}` }, [
        rect({ x, y: bottom - h, w: 200, h, radius: [14, 14, 0, 0], fill: isLast ? "#2f6bff" : "#c9c4b8" }),
        text({ x: x + 100, y: bottom - h - 14, anchor: "bottom", text: countUp(value, t, { start: 0.2 + 0.12 * i, length: 0.9 }) + props.unit, size: 40, weight: 700, color: isLast ? "#2f6bff" : "#1b1a17", opacity: grown }),
        text({ x: x + 100, y: bottom + 22, anchor: "top", text: label, size: 34, color: "#6d6a62" }),
      ]);
    }),
    path({ d: props.bars.map(([, value], i) => `${i ? "L" : "M"}${left + 140 + i * step} ${y(value) - 104}`).join(""), stroke: { width: 6, color: "#1b1a17", cap: "round" }, dash: [2, 18], trim: [0, progress(t, 1.3, 0.9, ease.inOut)] }),
  ];
}
