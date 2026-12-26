import { path, rect, text, measure } from "uncut";

const samples = [["Haxby", "DM Sans", 700], ["Haxby", "Inter", 400], ["Haxby", "DM Mono", 500]];

export default function render(_t, { width, height }) {
  return [
    rect({ w: width, h: height, fill: "#faf7f0" }),
    ...samples.flatMap(([word, font, weight], i) => {
      const [x, y, style] = [260, 90 + i * 310, { size: 230, font, weight }];
      const m = measure(word, style);
      const line = (at, color) => path({ d: `M${x - 60} ${y + at}H${x + m.w + 60}`, stroke: { width: 3, color } });
      return [
        rect({ x, y, w: m.w, h: m.h, fill: "#00000010" }),
        text({ x, y, text: word, ...style, color: "#1c1b19" }),
        line(m.baseline, "#e0442e"),
        line(m.baseline - m.xHeight, "#2f6bff"),
        line(m.baseline - m.capHeight, "#1d9a5b"),
      ];
    }),
  ];
}
