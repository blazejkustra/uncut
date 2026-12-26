import { ellipse, group, path, rect, text, camera, keys, progress, random, spring, ease } from "uncut";

export const props = { from: "Kraków", to: "Gdańsk" };

const rnd = random("rivers");
const [LAND, RIVER, ROUTE] = [
  "M520 210C760 120 1010 160 1290 200S1650 330 1630 560 1500 940 1220 980 760 1010 600 900 380 640 400 470 430 250 520 210Z",
  "M960 990C900 860 1010 800 1040 690S930 520 960 420 1010 260 985 170",
  "M1010 850C1130 760 1160 650 1090 560S900 440 985 250",
];
const towns = Array.from({ length: 26 }, () => [rnd.range(520, 1500), rnd.range(300, 900), rnd.range(3, 7)]);

export default function render(t, { width, height, props }) {
  const seen = camera.at(t, [{ at: 0, x: 1010, y: 760, zoom: 1.5 }, { at: 0.8, x: 990, y: 420, zoom: 1.35 }, { at: 2.6, x: 1000, y: 550, zoom: 1 }], { height });
  const drawn = progress(t, 0.5, 1.7, ease.inOut);
  const pin = (id, [x, y], label, at) => {
    const p = spring(t - at, "spring.land");
    return group({ id, name: label, x, y, opacity: Math.min(1, p) }, [
      ellipse({ anchor: "center", w: 34 * p, h: 34 * p, fill: "#ffffff", stroke: { width: 10, color: "#e2502f" } }),
      text({ x: 34, anchor: "left", text: label, size: 40, weight: 700, color: "#22312a", background: { fill: "#ffffffe6", padding: [16, 8], radius: 12 } }),
    ]);
  };
  return [
    rect({ w: width, h: height, fill: "#b9d7e2" }),
    group({ ...camera.look(seen, width, height), id: "map", name: "Map" }, [
      path({ d: LAND, fill: "#e9ead9", stroke: { width: 6, color: "#ffffff" }, shadow: { y: 10, blur: 30, color: "#2f58682e" } }),
      path({ d: RIVER, stroke: { width: 10, color: "#9cc6d6", cap: "round" } }),
      ...towns.map(([x, y, r]) => ellipse({ x, y, anchor: "center", w: 2 * r, h: 2 * r, fill: "#8d957f" })),
      path({ d: ROUTE, stroke: { width: 8, color: "#e2502f40", cap: "round" }, dash: [1, 20] }),
      path({ id: "route", name: "Route", d: ROUTE, stroke: { width: 10, color: "#e2502f", cap: "round" }, trim: [0, drawn] }),
      pin("from", [1010, 850], props.from, 0.2),
      pin("to", [985, 250], props.to, 2.1),
    ]),
    text({ x: 90, y: 90, text: `${Math.round(keys(t, [{ at: 0.5, value: 0 }, { at: 2.2, value: 486 }]))} km`, size: 96, weight: 800, color: "#22312a", tabular: true, font: "Inter" }),
  ];
}
