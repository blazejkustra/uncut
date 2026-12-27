import { ui, camera, cursorPath, rect, ellipse, path, group, text, spring } from "uncut";

const W = 1920;
const H = 1080;
const sky = (...stops) => rect({ w: W, h: H, fill: { linear: 180, stops } });
const LAKE = [
  sky("#8fb7d3", "#e9d3b4", "#f2c98f"),
  path({ d: "M0 620L380 330L640 560L980 260L1420 600L1680 430L1920 580V1080H0Z", fill: "#5d7186" }),
  path({ d: "M0 700Q500 610 980 690T1920 660V1080H0Z", fill: "#37505c" }),
  rect({ y: 760, w: W, h: 320, fill: { linear: 180, stops: ["#86a4ad", "#3f6470"] } }),
];
const DUSK = [
  sky("#2b2d56", "#8a4f7a", "#f19a6b"),
  ellipse({ x: 1240, y: 600, w: 190, h: 190, anchor: "center", fill: "#ffe2ad" }),
  path({ d: "M0 700Q420 560 900 700T1920 640V1080H0Z", fill: "#2a2745" }),
  path({ d: "M0 860Q700 760 1200 860T1920 820V1080H0Z", fill: "#191a33" }),
];
const TRAIL = [
  sky("#a9cfe0", "#dfe9dd"),
  path({ d: "M0 520Q520 330 1080 520T1920 440V1080H0Z", fill: "#7f9b6a" }),
  path({ d: "M0 720Q700 560 1920 760V1080H0Z", fill: "#4f7048" }),
  path({ d: "M820 1080Q900 860 1010 760Q1080 690 1030 610L1060 608Q1140 700 1090 790Q1020 900 1120 1080Z", fill: "#d9c7a0" }),
];

const media = [
  { name: "Lake at noon", image: LAKE, duration: 42 },
  { name: "Trail, first climb", image: TRAIL, duration: 95 },
  { name: "Dusk from the ridge", image: DUSK, duration: 31 },
];
const clips = [
  { track: "Titles", kind: "text", name: "Above the lake", start: 0.4, duration: 3.4, at: 3.4, isChanged: true },
  { track: "Footage", name: "Lake at noon", image: LAKE, start: 0, duration: 4.5 },
  { track: "Footage", name: "Trail, first climb", image: TRAIL, start: 4.5, duration: 5.5 },
  { track: "Footage", name: "Dusk from the ridge", image: DUSK, start: 10, duration: 4 },
  { track: "Voice", kind: "speech", name: "Narration", start: 1.2, duration: 9 },
  { track: "Music", kind: "music", name: "Slow morning", start: 0, duration: 14 },
];

export default function render(t, { width, height }) {
  const title = text({ x: 140, y: 800, text: "Above the lake", size: 130, weight: 700, letterSpacing: -0.02, opacity: spring(t - 3.4) });
  const editor = {
    title: "Ridge walk", time: t, radius: 0,
    library: { media },
    viewer: { frame: [LAKE, title], time: 1.5 },
    timeline: { clips, playhead: 1.5, seconds: 14 },
    agent: {
      isBusy: t > 1.7 && t < 4,
      items: [
        { message: "Give the opening a title", at: 1.75 },
        { step: "Read the timeline", at: 2.1, done: 2.7, took: "0.6 s" },
        { step: "Placed a title", at: 2.7, done: 3.4, took: "0.7 s" },
        { reply: "The film opens with its name now, over the calm half of the picture.", at: 3.5 },
        { edits: ["Added the text Above the lake"], at: 4.2 },
      ],
      composer: { text: "Give the opening a title", typeAt: 0.3, perSecond: 26, sendAt: 1.6 },
    },
  };
  const send = ui.frame("editor", editor, "agent.composer.send");
  const composer = ui.frame("editor", editor, "agent.composer");
  const clip = ui.frame("editor", editor, "timeline.clip.0");
  const close = camera.frame(composer, { width, height, fit: true, safe: 260 });
  const cam = camera.at(t, [{ at: 0, ...close }, { at: 1.7, x: 720, y: 450, zoom: width / 1440, length: 1.1 }], { height });
  const point = cursorPath(t, [{ x: 1180, y: 700, at: 0 }, { x: send.x + 14, y: send.y + 14, click: 1.6 }, { x: clip.x + 200, y: clip.y + 60, at: 2.6 }]);
  return [
    rect({ w: width, h: height, fill: "#0a0a0a" }),
    group(camera.look(cam, width, height), [ui.editor(editor), ui.cursor(point)]),
  ];
}
