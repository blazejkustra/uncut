import { ui, rect, path, column, group } from "uncut";

const SEA = [
  rect({ w: 1920, h: 1080, fill: { linear: 180, stops: ["#f3c79a", "#e58d74"] } }),
  path({ d: "M0 640H1920V1080H0Z", fill: "#355a72" }),
  path({ d: "M1100 640Q1300 420 1920 470V700Q1500 720 1100 640Z", fill: "#23394a" }),
];
const CLIFF = [
  rect({ w: 1920, h: 1080, fill: { linear: 180, stops: ["#9cc4dc", "#dfe8e4"] } }),
  path({ d: "M0 420L760 500L900 1080H0Z", fill: "#8d6f55" }),
  path({ d: "M860 860Q1300 800 1920 860V1080H900Z", fill: "#3f7f8c" }),
];

export default function render(t, { width, height }) {
  return [
    rect({ w: width, h: height, fill: "#24303a" }),
    group({ scale: height / 1080 }, [
      ui.export({ x: 60, y: 50, frame: SEA, file: "Harbour film", length: 24, quality: "High", progress: t / 3, details: "1920×1080, 30 fps, H.264. About 41 MB." }),
      column({ x: 990, y: 50, padding: 28, radius: 14, fill: "#121212" }, [
        ui.storyboard({ w: 560, time: t, title: "A day at the harbour", facts: [["Length", "24 seconds"], ["Look", "Warm, low sun"]], status: "Waiting for your approval", beats: [
          { title: "Boats leave", text: "The first boat crosses the frame.", note: "Music fades in", start: 0, end: 4, image: SEA, at: 0.2 },
          { title: "The cliff road", text: "Two walkers, seen from far away.", start: 4, end: 9, image: CLIFF, at: 0.6 },
        ] }),
      ]),
      ui.question({ x: 990, y: 520, text: "It is open beside the chat." }),
      ui.button({ x: 1360, y: 520, label: "Export", scale: 1.4 }),
      ui.button({ x: 1490, y: 520, label: "Replace", icon: "film", kind: "secondary", scale: 1.4 }),
      column({ x: 1340, y: 590, w: 300, padding: 20, radius: 14, fill: "#121212" }, [
        ui.review({ w: 260, time: t, title: "2 things to fix", scores: { hook: 6, readability: 8, sound: 4.5 }, notes: [{ text: "The title leaves too fast to read.", time: 11, image: CLIFF }] }),
      ]),
      ui.menu({ x: 990, y: 680, active: "Split", items: [{ label: "Add to chat", icon: "message-square", keys: "⌘L" }, { label: "Split", icon: "scissors-line-dashed", keys: "S" }, { label: "Duplicate", icon: "copy", keys: "⌘D" }, "-", { label: "Delete", icon: "trash", isDanger: true }] }),
      ui.inspector({ x: 1660, y: 50, w: 220, h: 380, sections: [{ title: "Picture", rows: [{ label: "Fill", on: true }, { label: "Border", color: "#e6b84a" }, { label: "Speed", value: "1.5×" }] }, { title: "Follow", isOpen: false }] }),
      ui.timeline({ x: 60, y: 690, w: 880, h: 330, playhead: 4 * t, clips: [
        { track: "Main", name: "Boats leave", image: SEA, start: 0, duration: 8, isSelected: true }, { track: "Main", name: "The cliff road", image: CLIFF, start: 8, duration: 10 },
        { track: "Captions", kind: "captions", name: "Every morning at six", start: 2, duration: 5 }, { track: "Graphics", kind: "graphic", name: "Route map", start: 9, duration: 6 },
        { track: "Sounds", kind: "sound", name: "Horn", start: 1, duration: 3 }, { track: "Music", kind: "music", name: "Low tide", start: 0, duration: 18 },
      ] }),
      ui.cursor({ x: 1130, y: 735, agent: "Editor" }),
    ]),
  ];
}
