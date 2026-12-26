import { row, group, ellipse, text, clamp } from "uncut";

export const props = { label: "Live", color: "#FF4D6D" };

const DOT = 22;

function ring(t, color) {
  const pulse = 10 * (0.5 + 0.5 * Math.sin(t * 6));
  const around = DOT + 2 * pulse;
  const middle = { x: DOT / 2, y: DOT / 2, anchor: "center", fill: color };
  return group({ w: DOT, h: DOT, id: "ring", name: "Ring" }, [
    ellipse({ ...middle, w: around, h: around, opacity: 0.35 }),
    ellipse({ ...middle, w: DOT, h: DOT }),
  ]);
}

export default function render(t, { width, height, props }) {
  return row(
    {
      id: "badge",
      name: "Badge",
      x: width * 0.05,
      y: height * 0.07,
      gap: 16,
      padding: [26, 14],
      align: "center",
      radius: 34,
      fill: "#111111",
      opacity: clamp(t * 5, 0, 1),
    },
    [ring(t, props.color), text({ text: props.label, size: 40, weight: 700, lineHeight: 1, color: "#ffffff" })],
  );
}
