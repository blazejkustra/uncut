import { group, rect, text, measure, progress, spring, ease } from "uncut";

export const props = { name: "Maya Okafor", role: "Head of field recording", accent: "#e6b84a" };

export default function render(t, { height, duration, props }) {
  const leave = progress(t, duration - 0.5, 0.5, ease.in);
  const bar = Math.min(1, spring(t - 0.1, "spring.snap")) * (1 - leave);
  const lift = progress(t, 0.25, 0.6, ease.out) - leave;
  const second = progress(t, 0.4, 0.6, ease.out) - leave;
  const name = { size: 84, weight: 700, letterSpacing: -0.02 };
  const role = { size: 40, weight: 500 };
  const width = Math.max(measure(props.name, name).w, measure(props.role, role).w) + 20;
  return [
    group({ x: 120, y: height - 280, w: 48 + width, h: 170 }, [
      rect({ id: "bar", name: "Bar", y: 170, anchor: "bottom-left", w: 12, h: 170 * bar, radius: 6, fill: props.accent }),
      group({ x: 44, w: width, h: 102, clip: true }, [
        text({ id: "name", name: "Name", y: 110 * (1 - lift), text: props.name, ...name }),
      ]),
      group({ x: 44, y: 108, w: width, h: 58, clip: true }, [
        text({ id: "role", name: "Role", y: 60 * (1 - second), text: props.role, ...role, color: "#ffffffc7" }),
      ]),
    ]),
  ];
}
