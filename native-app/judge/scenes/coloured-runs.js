import { rect, text, measure, progress, ease } from "uncut";

const quote = ["We shot it in ", { text: "one night", color: "#ff7a45", weight: 800 }, ", with ", { text: "two lamps", color: "#ffd166", italic: true }, " and a ", { text: "borrowed van", font: "DM Mono", color: "#8fd0ff" }, "."];

export default function render(t, { width, height }) {
  const style = { size: 110, weight: 500, w: 1400, lineHeight: 1.25, letterSpacing: -0.01 };
  const m = measure(quote, style);
  const words = (i) => {
    const p = progress(t, 0.1 + 0.08 * i, 0.5, ease.out);
    return { opacity: p, y: 40 * (1 - p) };
  };
  return [
    rect({ w: width, h: height, fill: "#171a21" }),
    rect({ x: 200, y: (height - m.h) / 2, w: 10, h: m.h, radius: 5, fill: "#ff7a45" }),
    text({ x: 260, y: (height - m.h) / 2, text: quote, ...style, words }),
  ];
}
