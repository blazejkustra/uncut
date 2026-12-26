import { confetti, group, rect, text, shader, spring, progress } from "uncut";

export const props = { title: "Shipped" };

const glow = `
fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f {
  let p = (uv - vec2f(0.5, 0.52)) * vec2f(size.x / size.y, 1.0);
  let wave = 0.5 + 0.5 * sin(8.0 * length(p) - 2.0 * t + param(0) * atan2(p.y, p.x));
  let light = exp(-3.0 * dot(p, p)) * (0.75 + 0.25 * wave);
  return vec4f(mix(vec3f(0.05, 0.04, 0.12), vec3f(0.42, 0.24, 0.86), light), 1.0);
}`;

export default function render(t, { width, height, props }) {
  const land = spring(t - 0.2, "spring.land");
  return [
    shader({ id: "backdrop", name: "Backdrop", w: width, h: height, wgsl: glow, params: [3] }),
    group({ x: width / 2, y: height / 2, w: 900, h: 260, anchor: "center", scale: land, opacity: Math.min(1, land) }, [
      text({ id: "title", name: "Title", x: 450, y: 130, anchor: "center", text: props.title, size: 220, weight: 800, letterSpacing: -0.03 }),
    ]),
    confetti({ id: "confetti", name: "Confetti", time: t - 0.4, seed: 7, count: 420, origin: [0.5, 0.62], opacity: 1 - progress(t, 3.2, 0.6) }),
  ];
}
