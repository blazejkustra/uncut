import { rect, ellipse, text } from "uncut";

const words = ["Cut", "the", "noise.", "Keep", "the", "story.", "Ship", "it", "today."];
const secondsPerWord = 3;
const dots = 60;

/** How far a canvas sets the middle of its letters above that of their line, of the size. */
const canvasMiddle = 0.048;

const easeOut = (x) => 1 - Math.pow(1 - Math.min(1, Math.max(0, x)), 3);

function background(t, width, height) {
  const angle = 180 - (Math.atan2(width, height) * 180) / Math.PI;
  const from = `hsl(${220 + 20 * Math.sin(t / 3)}, 60%, 14%)`;
  const to = `hsl(${280 + 20 * Math.cos(t / 4)}, 55%, 24%)`;
  return rect({ w: width, h: height, fill: { linear: angle, stops: [from, to] } });
}

function dot(i, t, x, y) {
  const angle = i * 2.39996 + t * (0.4 + (i % 5) * 0.1);
  const distance = 90 + i * 9 + 40 * Math.sin(t * 2 + i);
  const size = 2 * (6 + (i % 7) * 3);
  const fill = `hsla(${(i * 11 + t * 40) % 360}, 80%, 65%, 0.75)`;
  return ellipse({ x: x + Math.cos(angle) * distance, y: y + Math.sin(angle) * distance, w: size, h: size, anchor: "center", fill });
}

function word(t, x, y) {
  const local = t % secondsPerWord;
  const enter = easeOut(local / 0.6);
  const leave = easeOut((local - secondsPerWord + 0.4) / 0.4);
  const [size, scale] = [220, 0.8 + 0.2 * enter];
  return text({
    id: "word",
    x: x + (1 - enter) * -900 + leave * 900,
    y: y + canvasMiddle * size * scale,
    anchor: "center",
    scale,
    text: words[Math.floor(t / secondsPerWord) % words.length],
    font: "Helvetica",
    size,
    weight: 800,
    color: "#ffffff",
  });
}

export default function render(t, { width, height }) {
  const [x, y] = [width / 2, height / 2];
  return [background(t, width, height), ...Array.from({ length: dots }, (_, i) => dot(i, t, x, y)), word(t, x, y)];
}
