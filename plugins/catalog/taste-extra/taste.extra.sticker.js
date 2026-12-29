import { row, text, clamp } from "uncut";

export const props = { label: "New", color: "#FFD84D" };

export default function render(t, { width, height, props }) {
  return row(
    {
      id: "sticker",
      name: "Sticker",
      x: width * 0.94,
      y: height * 0.08,
      anchor: "top-right",
      padding: [34, 18],
      radius: 40,
      fill: props.color,
      shadow: { x: 0, y: 8, blur: 24, color: "#00000040" },
      rotate: 6,
      scale: 0.6 + 0.4 * clamp(t * 4, 0, 1),
      opacity: clamp(t * 6, 0, 1),
    },
    [text({ text: props.label, size: 44, weight: 700, lineHeight: 1, color: "#111111" })],
  );
}
