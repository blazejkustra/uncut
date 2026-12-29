import { row, text, clamp } from "uncut";

export const props = { label: "New", color: "#4D7CFF" };

// Draws one frame. `t` is in seconds, `width` and `height` are the frame's in pixels, and the same
// input has to draw the same picture.
export default function render(t, { width, height, props }) {
  return row(
    {
      id: "badge",
      name: "Badge",
      x: width * 0.05,
      y: height * 0.07,
      padding: [28, 14],
      align: "center",
      radius: 34,
      fill: props.color,
      opacity: clamp(t * 5, 0, 1),
    },
    [text({ text: props.label, size: 40, weight: 700, lineHeight: 1, color: "#ffffff" })],
  );
}
