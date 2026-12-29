import { column, ellipse, group, rect, row, text, progress, spring, ease, mix } from "uncut";

export const props = { title: "Saturday run", distance: "12.4", time: "1:04:18" };

const W = 420;
const bars = [0.35, 0.5, 0.42, 0.7, 0.55, 0.92, 0.6];

const screen = (t, props) => [
  rect({ w: W, h: 860, fill: "#101418" }),
  column({ x: 32, y: 56, gap: 14 }, [
    text({ text: props.title, size: 30, weight: 600, color: "#9fb0bd" }),
    row({ gap: 10, align: "end" }, [text({ text: props.distance, size: 110, weight: 800, letterSpacing: -0.04, lineHeight: 1 }), text({ text: "km", size: 36, color: "#9fb0bd" })]),
  ]),
  ...bars.map((bar, i) => {
    const h = 300 * bar * Math.min(1, spring(t - 0.8 - 0.05 * i));
    return rect({ x: 32 + i * 52, y: 620 - h, w: 40, h, radius: 10, fill: i === 5 ? "#ff7a45" : "#26313a" });
  }),
  row({ x: 32, y: 680, w: W - 64, h: 120, padding: [24, 0], justify: "between", align: "center", radius: 26, fill: "#1b2229" }, [
    text({ text: "Time", size: 30, color: "#9fb0bd" }),
    text({ text: props.time, size: 40, weight: 700 }),
  ]),
];

export default function render(t, { width, height, props }) {
  const land = Math.min(1, spring(t - 0.1));
  const turn = progress(t, 1.4, 1.4, ease.glide);
  return [
    rect({ w: width, h: height, fill: { radial: [0.5, 0.45], stops: ["#ffd9c2", "#f08a5d"] } }),
    ellipse({ x: width / 2, y: height - 90, anchor: "center", w: 620, h: 70, fill: "#7a2e1060", blur: 50 }),
    group({
      id: "phone", name: "Phone", x: width / 2, y: height / 2 + 500 * (1 - land), anchor: "center", w: W + 36, h: 896,
      rotateY: mix(mix(-60, -28, land), 24, turn), rotateX: 8, perspective: 1600,
    }, [
      rect({ w: W + 36, h: 896, radius: 72, fill: { linear: 120, stops: ["#4a4f55", "#17191c", "#3a3e43"] } }),
      group({ x: 18, y: 18, w: W, h: 860, clip: { radius: 56 } }, screen(t, props)),
    ]),
  ];
}
