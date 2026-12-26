import { group, rect, text, progress, spring, ease, mix } from "uncut";

export const props = { first: "Cut the noise.", second: "Keep the story." };

export default function render(t, { width, height, props }) {
  const swap = progress(t, 1.8, 0.7, ease.glide);
  const words = (from) => (i) => {
    const p = spring(t - from - 0.09 * i, "spring.settle");
    return { y: 120 * (1 - p), rotate: 8 * (1 - p), opacity: Math.min(1, 1.6 * p) };
  };
  const chars = (i) => {
    const p = progress(t, 2.2 + 0.03 * i, 0.5, ease.back);
    return { scale: p, y: 60 * (1 - p), color: mix("#ff5a36", "#14110f", progress(t, 2.6 + 0.03 * i, 0.4)) };
  };
  const line = { x: width / 2, y: height / 2, anchor: "center", size: 190, weight: 800, letterSpacing: -0.035 };
  return [
    rect({ w: width, h: height, fill: "#14110f" }),
    text({ ...line, id: "first", name: "First line", text: props.first, y: height / 2 - 500 * swap, words: words(0.1), opacity: 1 - swap }),
    rect({ y: height * (1 - swap), w: width, h: height * swap, fill: "#ffcf4a" }),
    text({ ...line, id: "second", name: "Second line", at: 2.2, text: props.second, chars }),
    group({ x: width / 2, y: height - 150, opacity: progress(t, 0.6, 0.5) * (1 - swap) }, [
      rect({ anchor: "center", w: 420 * progress(t, 0.6, 1.2, ease.inOut), h: 8, radius: 4, fill: "#ff5a36" }),
    ]),
  ];
}
