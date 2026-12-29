import { group, rect, ellipse, text, globe, globePoint, progress, spring, mix, ease } from "uncut";

const CITIES = [
  { name: "Lisbon", at: [38.72, -9.14], side: -1, start: 0.6 },
  { name: "Nairobi", at: [-1.29, 36.82], side: -1, start: 1.4 },
  { name: "Singapore", at: [1.35, 103.82], side: 1, start: 2.2 },
];
const GOLD = "#ffd166";

export default function render(t, { width: W, height: H }) {
  const arc = (from, to, start) => ({ from: CITIES[from].at, to: CITIES[to].at, progress: progress(t, start, 0.8, ease.inOut), color: GOLD, width: 5 });
  const earth = {
    x: W * 0.62, y: H * 0.5, r: H * 0.42, rotation: mix(-30, 44, progress(t, 0, 2.2, ease.glide)), speed: 1.5, tilt: 14,
    sphere: "#0d2a42", dot: "#6fb3dd", rim: "#8fd0ff", arcs: [arc(0, 1, 0.7), arc(1, 2, 1.5), arc(2, 0, 2.4)],
  };
  const pin = ({ name, at, side, start }) => {
    const place = globePoint(earth, at);
    const p = spring(t - start, "spring.land");
    return group({ x: place.x, y: place.y, opacity: progress(place.front, 0, 0.15) * progress(t, start, 0.1) }, [
      ellipse({ w: 24, h: 24, anchor: "center", scale: p, fill: GOLD, stroke: { width: 5, color: "#ffffff" } }),
      text({ x: 34 * side, anchor: side > 0 ? "left" : "right", text: name, size: 36, weight: 700, color: "#08131f", scale: mix(0.7, 1, p),
        background: { fill: "#ffffff", padding: [20, 10], radius: 28 } }),
    ]);
  };
  return [
    rect({ w: W, h: H, fill: { radial: [0.62, 0.5], stops: ["#17405f", "#08131f"] } }),
    globe(earth),
    CITIES.map(pin),
    text({ x: W * 0.06, y: H * 0.5, anchor: "left", w: W * 0.3, text: "Three cities. One release.", size: 92, weight: 700, lineHeight: 1.05, letterSpacing: -0.03 }),
  ];
}
