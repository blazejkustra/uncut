import { particles, rect, textPoints, noise, mix, progress, random, ease } from "uncut";

const COUNT = 4000;
const style = { size: 420, weight: 800, count: COUNT, seed: 4 };
const [first, second] = [textPoints("2025", style), textPoints("2026", style)];
const rnd = random(9);
const cloud = first.map(() => [rnd.range(-960, 960), rnd.range(-540, 540)]);

export default function render(t, { width, height }) {
  const gather = progress(t, 0.1, 1.1, ease.inOut);
  const turn = progress(t, 1.8, 0.9, ease.inOut);
  const loose = 40 * Math.sin(Math.PI * turn);
  const points = mix(mix(cloud, first, gather), second, turn).map(([x, y], i) => [x + loose * noise(i, t), y + loose * noise(i, t, 2)]);
  return [
    rect({ w: width, h: height, fill: "#0d1117" }),
    particles({ id: "year", name: "Year", x: width / 2, y: height / 2, points, size: 5, colors: ["#ffd166", "#ff7a45", "#f4f1ea"] }),
  ];
}
