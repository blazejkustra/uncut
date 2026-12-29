import { column, group, rect, text, countUp, formatNumber, progress, ease } from "uncut";

export const props = { value: 48250, goal: 50000, label: "trees planted since March" };

export default function render(t, { width, height, props }) {
  const share = progress(t, 0.3, 1.8, ease.out);
  const full = (props.value / props.goal) * share;
  return [
    rect({ w: width, h: height, fill: { linear: 160, stops: ["#0f2a1d", "#07140e"] } }),
    column({ x: width / 2, y: height / 2, anchor: "center", align: "center", gap: 28 }, [
      text({ id: "value", name: "Value", text: countUp(props.value, t, { start: 0.3, length: 1.8 }), font: "Inter", size: 260, weight: 800, letterSpacing: -0.04, tabular: true }),
      text({ text: props.label, size: 52, weight: 500, color: "#b9d8c6", opacity: progress(t, 0.1, 0.5) }),
      group({ w: 1100, h: 18, clip: { radius: 9 } }, [
        rect({ w: 1100, h: 18, fill: "#ffffff1f" }),
        rect({ id: "bar", name: "Bar", w: 1100 * full, h: 18, radius: 9, fill: "#7be0a4" }),
      ]),
      text({ text: `Goal ${formatNumber(props.goal)}`, size: 36, color: "#7fa891" }),
    ]),
  ];
}
