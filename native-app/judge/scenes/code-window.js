import { column, ellipse, group, rect, row, text, typewriter, measure, spring } from "uncut";

export const props = { file: "tempo.ts" };

const colors = { key: "#ff9d76", name: "#8fd0ff", text: "#a8e6a1", plain: "#e8e6e3" };
const code = [
  [["key", "export const "], ["name", "beats"], ["plain", " = (bpm, seconds) =>"]],
  [["plain", "  Math.floor((seconds * bpm) / 60);"]],
  [],
  [["key", "const "], ["name", "cuts"], ["plain", " = beats(120, film.length);"]],
  [["plain", "console.log("], ["text", "`${cuts} cuts, all on the beat`"], ["plain", ");"]],
];
const style = { font: "JetBrains Mono", size: 38, lineHeight: 1.6 };
const lengths = code.map((line) => line.reduce((sum, [, part]) => sum + part.length, 0));

export default function render(t, { width, height, props }) {
  const typed = Math.max(0, Math.floor((t - 0.5) * 55));
  let left = typed;
  const lines = code.map((line, i) => {
    const runs = line.map(([kind, part]) => {
      const shown = typewriter(part, left, 1);
      left = Math.max(0, left - part.length);
      return { text: shown, color: colors[kind] };
    });
    const before = lengths.slice(0, i).reduce((sum, length) => sum + length, 0);
    const isTyping = typed >= before && (typed < before + lengths[i] || i === code.length - 1);
    const content = runs.map((run) => run.text).join("");
    const caret = isTyping && t % 1 < 0.6 ? [rect({ x: measure(content, style).w + 4, y: 8, w: 4, h: 46, fill: "#ffffff" })] : [];
    return group({ w: 1000, h: 61 }, [...(content ? [text({ text: runs, ...style })] : []), ...caret]);
  });
  const p = spring(t, "spring.settle");
  return [
    rect({ w: width, h: height, fill: { linear: 135, stops: ["#28436b", "#7b4a86"] } }),
    column({ id: "window", name: "Window", x: width / 2, y: height / 2 + 80 * (1 - p), anchor: "center", opacity: Math.min(1, p), radius: 26, fill: "#16181d", stroke: { width: 2, color: "#ffffff1a" }, shadow: { y: 40, blur: 90, color: "#00000080" } }, [
      row({ w: 1240, h: 76, padding: [28, 0], gap: 14, align: "center", fill: "#1f2229", radius: [26, 26, 0, 0] }, [
        ...["#ff5f57", "#febc2e", "#28c840"].map((fill) => ellipse({ w: 20, h: 20, fill })),
        text({ x: 380, text: props.file, size: 28, weight: 500, color: "#9aa0a8" }),
      ]),
      column({ padding: [48, 40] }, lines),
    ]),
  ];
}
