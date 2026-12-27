const LOOK = {
  stage: "#0a0a0a", lane: "#0e0e0e", panel: "#121212", sheet: "#161616", raised: "#1b1b1b", popover: "#1f1f1f", hover: "#232323",
  bubble: "#242424", active: "#2c2c2c", segment: "#343434", hairline: "#ffffff12", border: "#ffffff17", strong: "#ffffff24",
  text: "#ededed", text2: "#a6a6a6", text3: "#8c8c8c", off: "#5c5c5c", white: "#ffffff", onWhite: "#0a0a0a",
  you: "#4a9eff", agent: "#e6b84a", ok: "#4cc38a", warning: "#f2994a", error: "#f2716b",
};
const KINDS = {
  video: { fill: "#252b33", ink: "#c9d1da", high: 52 },
  speech: { fill: "#10302f", ink: "#a9ddd8", wave: "#4fb3ab", high: 64 },
  music: { fill: "#14301f", ink: "#aadfc0", wave: "#4fae78", high: 64 },
  sound: { fill: "#2a2f14", ink: "#d3dca0", wave: "#94a347", high: 52 },
  text: { fill: "#2d2845", ink: "#d3cbf2", high: 30 },
  graphic: { fill: "#372c17", ink: "#ead3a4", high: 40 },
  captions: { fill: "#1d2a42", ink: "#b9cdf0", high: 30 },
  sequence: { fill: "#333333", ink: "#d5d5d5", high: 52 },
};
const TINY = [11, 14];
const SMALL = [12, 16];
const BODY = [13, 18];
const CHAT = [14, 21];
const TITLE = [15, 20];
const DESIGN = [1920, 1080];
const LATER = 1e6;

const line = (x, y, content, [size, high] = BODY, { color = LOOK.text, weight = 400, ...more } = {}) =>
  text({ x, y, text: content, font: "Inter", size, lineHeight: high / size, weight, color, ...more });
const oneLine = (x, y, w, content, type, more) => line(x, y, content, type, { w, maxLines: 1, ...more });

const MOST_KEPT = 1000;
const kept = (make) => {
  const known = new Map();
  return (...asked) => {
    const key = asked.join("\n");
    if (!known.has(key)) {
      if (known.size >= MOST_KEPT) known.clear();
      known.set(key, make(...asked));
    }
    return known.get(key);
  };
};
const boxOf = kept((content, size, high, weight, w) => measure(content, { font: "Inter", size, lineHeight: high / size, weight, w: w || undefined }));
const heightOf = (content, w, [size, high], weight = 400) => boxOf(content || " ", size, high, weight, w).h;
const widthOf = (content, [size, high] = BODY, weight = 400) => boxOf(content, size, high, weight, 0).w;

const icon = (name, x, y, { size = 16, color = LOOK.text2 } = {}) => {
  const d = ICONS[name];
  if (!d) throw new TypeError(`ui has no icon ${JSON.stringify(name)}: it has ${Object.keys(ICONS).join(", ")}`);
  const drawn = name.endsWith("-fill") ? { fill: color } : { stroke: { width: 1.9, color } };
  return group({ x: x - size / 2, y: y - size / 2, scale: size / 24 }, [path({ d, ...drawn })]);
};
const key = (name, x, y, isActive) => [
  isActive && rect({ x: x - 14, y: y - 14, w: 28, h: 28, radius: 6, fill: LOOK.active }),
  icon(name, x, y, { color: isActive ? LOOK.text : LOOK.text2 }),
];
const picked = (content, x, y, type, more) => {
  const w = widthOf(content, type, more?.weight);
  return [line(x, y, content, type, more), icon("chevron-down", x + w + 11, y + type[1] / 2, { size: 12, color: more?.color ?? LOOK.text2 })];
};

// A picture is a media's id, a file in graphics/ or a drawing of 1920 x 1080.
const picture = (source, w, h, radius = 0) => {
  if (typeof source === "string") return image({ src: source, w, h, fit: "cover", radius });
  if (!Array.isArray(source)) return rect({ w, h, radius, fill: { linear: 160, stops: ["#2f3640", "#1d2127"] } });
  const scale = Math.max(w / DESIGN[0], h / DESIGN[1]);
  return group({ w, h, clip: { radius } }, [group({ x: (w - DESIGN[0] * scale) / 2, y: (h - DESIGN[1] * scale) / 2, scale }, source)]);
};

const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;
const timecode = (seconds, fps = 30) => {
  const frames = Math.max(0, Math.round(seconds * fps));
  const whole = Math.floor(frames / fps);
  return [whole / 3600, (whole / 60) % 60, whole % 60, frames % fps].map((part) => String(Math.floor(part)).padStart(2, "0")).join(":");
};
const arrived = (time, at) => (at === undefined ? 1 : progress(time, at, 0.35, ease.out));

const part = (w, h) => ({ w, h, nodes: [], spots: {} });
const spot = (into, name, x, y, w, h) => (into.spots[name] = { x, y, w, h });
const lay = (into, name, own, x, y, more = {}) => {
  into.nodes.push(group({ x, y, w: own.w, h: own.h, ...more }, own.nodes));
  spot(into, name, x, y, own.w, own.h);
  for (const [inner, box] of Object.entries(own.spots)) into.spots[`${name}.${inner}`] = { ...box, x: x + box.x, y: y + box.y };
};

const drawButton = ({ label = "Export", kind = "primary", press = 1, icon: sign, w }) => {
  const [fill, color] = { primary: [LOOK.white, LOOK.onWhite], secondary: [LOOK.active, LOOK.text], quiet: ["transparent", LOOK.text], danger: [LOOK.error, LOOK.onWhite] }[kind];
  const own = part(w ?? widthOf(label, BODY, 500) + 28 + (sign ? 22 : 0), 28);
  const middle = [own.w / 2, 14];
  own.nodes.push(group({ x: middle[0], y: middle[1], w: own.w, h: 28, anchor: "center", scale: press }, [
    rect({ w: own.w, h: 28, radius: 6, fill }),
    sign && icon(sign, 20, 14, { color }),
    line(middle[0] + (sign ? 11 : 0), 14, label, BODY, { color, weight: 500, anchor: "center" }),
  ]));
  return own;
};

const drawTopBar = ({ w = 1440, title = "Film", view = "Edit", exportLabel = "Export", press = 1 }) => {
  const own = part(w, 44);
  const views = ["Chat", "Edit", "Timeline"];
  const widths = views.map((name) => widthOf(name, BODY, 500) + 28);
  const across = widths.reduce((sum, wide) => sum + wide, 0);
  let x = (w - across) / 2;
  own.nodes.push(
    rect({ w, h: 44, fill: LOOK.stage }),
    ["#ff5f57", "#febc2e", "#28c840"].map((fill, i) => ellipse({ x: 14 + 20 * i, y: 16, w: 12, h: 12, fill })),
    icon("panel-left", 90, 22, { color: LOOK.text }),
    picked(title, 118, 13, BODY, { weight: 500 }),
    rect({ x: x - 2, y: 8, w: across + 4, h: 28, radius: 8, fill: LOOK.raised }),
  );
  views.forEach((name, i) => {
    if (name === view) own.nodes.push(rect({ x, y: 10, w: widths[i], h: 24, radius: 6, fill: LOOK.segment }));
    own.nodes.push(line(x + widths[i] / 2, 22, name, BODY, { weight: 500, anchor: "center", color: name === view ? LOOK.text : LOOK.text2 }));
    spot(own, name.toLowerCase(), x, 8, widths[i], 28);
    x += widths[i];
  });
  const button = drawButton({ label: exportLabel, press });
  const right = w - 12 - button.w;
  lay(own, "export", button, right, 8);
  own.nodes.push(
    icon("undo-2", right - 132, 22),
    icon("redo-2", right - 102, 22, { color: LOOK.off }),
    icon("sliders-horizontal", right - 58, 22),
    icon("message-square", right - 28, 22, { color: LOOK.text }),
  );
  return own;
};

const TABS = ["film", "text-quote", "type", "blend", "music", "circle-dot", "image-plus", "swatch-book"];
const drawLibrary = ({ w = 296, h = 548, title = "Media", tab = 0, media = [], time = LATER }) => {
  const own = part(w, h);
  own.nodes.push(
    rect({ w, h, fill: LOOK.panel }),
    TABS.map((name, i) => key(name, 26 + 34 * i, 22, i === tab)),
    line(16, 54, title, BODY, { weight: 600 }),
    icon("search", w - 79, 63), icon("arrow-up-down", w - 51, 63), icon("plus", w - 23, 63),
  );
  const wide = (w - 40) / 2;
  const high = Math.round((wide * 9) / 16);
  media.forEach(({ name, image: source, duration, at }, i) => {
    const [x, y] = [16 + (i % 2) * (wide + 8), 81 + Math.floor(i / 2) * (high + 32)];
    const p = arrived(time, at);
    const length = duration === undefined ? "" : clock(duration);
    const badge = widthOf(length || " ", TINY, 500) + 10;
    own.nodes.push(group({ x: x + wide / 2, y: y + high / 2, w: wide, h: high, anchor: "center", opacity: p, scale: 0.92 + 0.08 * p }, [
      picture(source, wide, high, 4),
      length !== "" && [rect({ x: wide - badge - 4, y: high - 21, w: badge, h: 17, radius: 4, fill: "#000000a6" }), line(wide - 9, high - 19.5, length, TINY, { weight: 500, anchor: "top-right" })],
      oneLine(0, high + 7, wide, name ?? "", SMALL, { color: LOOK.text2 }),
    ]));
    spot(own, `media.${i}`, x, y, wide, high);
  });
  return { ...own, nodes: [group({ w, h, clip: true }, own.nodes)] };
};

const drawViewer = ({ w = 784, h = 548, frame, canvas = DESIGN, time = 0, fps = 30, isPlaying = false, press = 1 }) => {
  const own = part(w, h);
  const scale = Math.min((w - 28) / canvas[0], (h - 72) / canvas[1]);
  const [fw, fh] = [canvas[0] * scale, canvas[1] * scale];
  const [fx, fy] = [(w - fw) / 2, (h - 44 - fh) / 2];
  const code = timecode(time, fps);
  const quiet = code.match(/^[0:]*/)[0].slice(0, code.length - 1);
  const bar = h - 22;
  const drawn = Array.isArray(frame) ? group({ w: fw, h: fh, clip: true }, [group({ scale }, frame)]) : frame && picture(frame, fw, fh);
  own.nodes.push(
    rect({ w, h, fill: LOOK.stage }),
    group({ x: fx, y: fy }, [rect({ w: fw, h: fh, fill: "#000000" }), drawn]),
    line(16, bar - 9, [{ text: quiet, color: LOOK.off }, { text: code.slice(quiet.length), color: LOOK.text }], BODY, { tabular: true }),
    icon("skip-back", w / 2 - 36, bar), icon("skip-forward", w / 2 + 36, bar),
    group({ x: w / 2, y: bar, w: 30, h: 30, anchor: "center", scale: press }, [ellipse({ w: 30, h: 30, fill: LOOK.active }), icon(isPlaying ? "pause-fill" : "play-fill", 15, 15, { size: 13, color: LOOK.white })]),
    icon("volume-2", w - 113, bar), picked("Fit", w - 84, bar - 8, SMALL, { color: LOOK.text2 }), icon("maximize", w - 22, bar),
  );
  spot(own, "frame", fx, fy, fw, fh);
  spot(own, "play", w / 2 - 15, bar - 15, 30, 30);
  return own;
};

const waveOf = kept((kind, w, h, seed) => {
  const count = Math.max(2, Math.round(w / 3));
  const loud = (i) => {
    const grain = 0.55 + 0.45 * noise(i * 0.9, 7, seed);
    if (kind === "speech") return Math.max(0.04, noise(i * 0.06, 0, seed) + 0.25) * grain;
    if (kind === "sound") return Math.max(0.04, Math.exp(-i / (count * 0.3))) * grain;
    return (0.42 + 0.25 * noise(i * 0.03, 0, seed)) * grain;
  };
  const tops = Array.from({ length: count }, (_, i) => [((i + 0.5) * w) / count, (Math.min(1, loud(i)) * h) / 2]);
  const over = tops.map(([x, high]) => `${x.toFixed(1)} ${(h / 2 - high).toFixed(1)}`);
  const under = tops.map(([x, high]) => `${x.toFixed(1)} ${(h / 2 + high).toFixed(1)}`).reverse();
  return `M${over.join("L")}L${under.join("L")}Z`;
});

const drawClip = ({ name = "", kind = "video", image: source, isSelected, isChanged, seed }, w, h, i) => {
  const { fill, ink, wave } = KINDS[kind];
  const strip = wave || kind === "video" || kind === "sequence" ? 17 : h;
  const wide = ((h - strip) * 16) / 9;
  const tiles = kind === "video" && w > 24 ? Math.ceil(w / wide) : 0;
  const ring = isSelected ? LOOK.you : isChanged ? LOOK.agent : undefined;
  return [
    group({ w, h, clip: { radius: 4 } }, [
      rect({ w, h, fill }),
      Array.from({ length: tiles }, (_, n) => group({ x: n * wide, y: strip }, [picture(source, wide + 1.5, h - strip)])),
      wave && path({ y: strip, d: waveOf(kind, w, h - strip, seed ?? i + 1), fill: wave }),
      w > 24 && oneLine(7, strip / 2, w - 10, name, TINY, { color: ink, weight: 500, anchor: "left" }),
    ]),
    ring && rect({ x: 0.75, y: 0.75, w: w - 1.5, h: h - 1.5, radius: 3.5, stroke: { width: 1.5, color: ring } }),
  ];
};

const HEADS = 152;
const tracksOf = (clips, tracks) => {
  if (tracks) return tracks.map((track) => ({ high: KINDS[track.kind ?? "video"].high, ...track }));
  const names = [...new Set(clips.map((clip) => clip.track ?? "Main"))];
  const found = names.map((name) => ({ name, kind: clips.find((clip) => (clip.track ?? "Main") === name).kind ?? "video" }));
  const heard = found.filter(({ kind }) => KINDS[kind].wave);
  const isMain = ({ kind }) => kind === "video" || kind === "sequence";
  const over = found.filter((track) => !KINDS[track.kind].wave && !isMain(track));
  const seen = [...over, ...found.filter(isMain)];
  return [
    ...seen.map((track, i) => ({ ...track, label: `V${seen.length - i}`, high: KINDS[track.kind].high })),
    ...heard.map((track, i) => ({ ...track, label: `A${i + 1}`, high: KINDS[track.kind].high })),
  ];
};

const drawRuler = (w, shown, perSecond) => {
  const step = [0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600].find((seconds) => seconds * perSecond >= 64) ?? 1200;
  const marks = Array.from({ length: Math.floor((2 * shown) / step) + 1 }, (_, i) => (i * step) / 2);
  return marks.map((seconds, i) => {
    const x = HEADS + seconds * perSecond;
    const isNamed = i % 2 === 0 && i > 0 && x < w - 30;
    return [
      i > 0 && rect({ x, y: isNamed ? 54 : 59, w: 1, h: isNamed ? 10 : 5, fill: LOOK.off }),
      isNamed && line(x + 5, 46, step < 1 ? `${seconds.toFixed(1)} s` : clock(seconds), TINY, { color: LOOK.text3, tabular: true }),
    ];
  });
};

const drawTimeline = ({ w = 1440, h = 308, clips = [], tracks, playhead = 0, seconds, fps = 30, time = LATER, length: said }) => {
  const own = part(w, h);
  const end = clips.reduce((last, clip) => Math.max(last, clip.start + clip.duration), 1);
  const shown = seconds ?? end;
  const perSecond = (w - HEADS - 26) / shown;
  const lanes = tracksOf(clips, tracks);
  own.nodes.push(
    rect({ w, h, fill: LOOK.lane }), rect({ w, h: 40, fill: LOOK.panel }), rect({ y: 40, w: HEADS, h: h - 40, fill: LOOK.panel }), rect({ w, h: 1, fill: LOOK.border }),
    ["mouse-pointer-2", "scissors-line-dashed", "move-horizontal", "fold-horizontal", "hand"].map((name, i) => key(name, 24 + 30 * i, 20, i === 0)),
    w > 760 && line(184, 12, [{ text: "Project length  ", color: LOOK.text2 }, { text: said ?? clock(end), color: LOOK.text }, { text: "    Frame rate  ", color: LOOK.text2 }, { text: `${fps} fps`, color: LOOK.text }], SMALL),
    icon("magnet", w - 314, 20, { color: LOOK.you }), icon("link-2", w - 284, 20, { color: LOOK.you }), icon("rows-3", w - 254, 20),
    rect({ x: w - 214, y: 19, w: 92, h: 2, radius: 1, fill: LOOK.off }), ellipse({ x: w - 202, y: 14, w: 12, h: 12, fill: LOOK.white }),
    line(w - 100, 12, "Fit", SMALL, { color: LOOK.text2 }), icon("audio-lines", w - 61, 20, { size: 14 }), line(w - 50, 12, "Mixer", SMALL, { color: LOOK.text2 }),
    drawRuler(w, shown, perSecond),
    rect({ y: 64, w, h: 1, fill: LOOK.hairline }),
  );
  let y = 64;
  const tops = new Map();
  for (const { label = "", name, high } of lanes) {
    own.nodes.push(
      line(16, y + high / 2, label, TINY, { color: LOOK.text3, anchor: "left" }), oneLine(42, y + high / 2, HEADS - 50, name, SMALL, { weight: 500, anchor: "left" }),
      rect({ y: y + high, w, h: 1, fill: LOOK.hairline }),
    );
    tops.set(name, [y, high]);
    spot(own, `track.${name}`, HEADS, y, w - HEADS, high);
    y += high;
  }
  const laid = clips.map((clip, i) => {
    const track = tops.get(clip.track ?? "Main");
    if (!track) throw new TypeError(`ui.timeline: a clip lies on track ${JSON.stringify(clip.track)}, and there are ${[...tops.keys()].join(", ")}`);
    const [x, top, wide, high] = [HEADS + clip.start * perSecond, track[0] + 4, Math.max(2, clip.duration * perSecond - 1), track[1] - 6];
    const p = arrived(time, clip.at);
    spot(own, `clip.${i}`, x, top, wide, high);
    return p > 0 && group({ x, y: top - 8 * (1 - p), w: wide, h: high, opacity: p }, drawClip(clip, wide, high, i));
  });
  own.nodes.push(group({ w, h, clip: true }, laid));
  const at = HEADS + playhead * perSecond;
  own.nodes.push(rect({ x: at - 0.5, y: 50, w: 1, h: h - 50, fill: LOOK.white }), path({ x: at, y: 47, d: "M-5.5 2A2 2 0 0 1-3.5 0H3.5A2 2 0 0 1 5.5 2V7L0 12L-5.5 7Z", fill: LOOK.white }));
  spot(own, "playhead", at - 6, 47, 12, h - 47);
  return own;
};

const typed = ({ text: content = "", typeAt, perSecond = 24, sendAt }, time) => {
  if (sendAt !== undefined && time >= sendAt + 0.12) return "";
  return typeAt === undefined ? content : typewriter(content, time - typeAt, perSecond);
};
const isCaretSeen = (own, said, time) => {
  if (own.typeAt === undefined || time === LATER) return Boolean(own.caret);
  const isTyping = time >= own.typeAt && said.length < own.text.length;
  return isTyping || time % 1 < 0.5;
};

const drawComposer = ({ w = 336, placeholder = "Ask for an edit", model = "Opus 5.6", effort = "High", mode = "Auto", isBusy = false, isFocused = true, press, time = LATER, ...own }) => {
  const said = typed(own, time);
  const whole = heightOf(said, w - 38, CHAT);
  const box = part(w, 71 + whole);
  const bar = box.h - 23;
  const sent = own.sendAt === undefined ? 0 : progress(time, own.sendAt - 0.03, 0.09, ease.inOut) - progress(time, own.sendAt + 0.08, 0.13, ease.inOut);
  const isReady = said !== "";
  box.nodes.push(
    rect({ w, h: box.h, radius: 14, fill: LOOK.raised, stroke: { width: 1, color: isFocused ? "#6e6e6e" : LOOK.strong } }),
    line(19, 20, said || placeholder, CHAT, { w: w - 38, color: said ? LOOK.text : LOOK.text3 }),
  );
  if (isCaretSeen(own, said, time)) {
    const lines = Math.round(whole / CHAT[1]);
    const last = lines > 1 ? lastLine(said, w - 38) : said;
    box.nodes.push(rect({ x: 20 + (said ? widthOf(last, CHAT) : 0), y: 22 + (lines - 1) * CHAT[1], w: 1.5, h: 17, fill: LOOK.text }));
  }
  const modelWide = widthOf(model, SMALL, 500);
  const effortWide = widthOf(effort, SMALL);
  const next = 45 + modelWide + 6 + effortWide + 32;
  box.nodes.push(
    icon("plus", 23, bar), line(45, bar - 8, model, SMALL, { weight: 500 }), picked(effort, 51 + modelWide, bar - 8, SMALL, { color: LOOK.text2 }), picked(mode, next, bar - 8, SMALL, { color: LOOK.text2 }),
    group({ x: w - 23, y: bar, w: 28, h: 28, anchor: "center", scale: press ?? 1 - 0.08 * sent }, [
      ellipse({ w: 28, h: 28, fill: isReady ? LOOK.white : LOOK.active }),
      isBusy && !isReady ? rect({ x: 9.5, y: 9.5, w: 9, h: 9, radius: 2, fill: LOOK.text }) : icon("arrow-up", 14, 14, { color: isReady ? LOOK.onWhite : LOOK.off }),
    ]),
  );
  spot(box, "send", w - 37, bar - 14, 28, 28);
  spot(box, "text", 19, 20, w - 38, whole);
  return box;
};
const lastLine = (content, w) => {
  const pieces = content.split(/(?<=\s)/);
  let start = 0;
  for (let i = 1; i <= pieces.length; i++) if (widthOf(pieces.slice(start, i).join("").trimEnd(), CHAT) > w) start = i - 1;
  return pieces.slice(start).join("");
};

const drawMessage = ({ w = 328, text: content = "" }) => {
  const inner = Math.min(w * 0.88 - 24, Math.ceil(widthOf(content, CHAT)) + 1);
  const high = heightOf(content, inner, CHAT) + 16;
  const own = part(inner + 24, high);
  own.nodes.push(rect({ w: own.w, h: high, radius: 12, fill: LOOK.bubble }), line(12, 8, content, CHAT, { w: inner }));
  return own;
};

const spinner = (x, y, time) => arc({ x, y, r: 5.5, from: 300 * time, to: 300 * time + 250, stroke: { width: 1.6, color: LOOK.agent } });
const drawToolRow = ({ w = 328, label = "Read the timeline", took = "", at = 0, done, time = LATER }) => {
  const own = part(w, 28);
  const isRunning = done !== undefined && time < done;
  own.nodes.push(
    oneLine(0, 14, w - 60, label, BODY, { anchor: "left", color: isRunning ? LOOK.text : LOOK.text2 }),
    isRunning ? spinner(w - 8, 14, Math.max(0, time - at)) : line(w, 14, took, SMALL, { anchor: "right", color: LOOK.text3, tabular: true }),
  );
  return own;
};

const card = (w, h) => rect({ w, h, radius: 10, fill: LOOK.panel, stroke: { width: 1, color: LOOK.border } });
const drawChanges = ({ w = 328, title, edits = [], undo = "Undo", press = 1 }) => {
  const own = part(w, 86 + 26 * edits.length);
  own.nodes.push(card(w, own.h), line(13, 13, title ?? `${edits.length} ${edits.length === 1 ? "edit" : "edits"}`, BODY, { weight: 500 }));
  edits.forEach((edit, i) => {
    own.nodes.push(oneLine(13, 55 + 26 * i, w - 56, edit, SMALL, { anchor: "left", color: LOOK.text2 }), icon("undo-2", w - 21, 55 + 26 * i, { size: 13 }));
    spot(own, `edit.${i}`, 5, 42 + 26 * i, w - 10, 26);
  });
  own.nodes.push(line(13, own.h - 34, "Compare", SMALL, { color: LOOK.text2 }), line(81, own.h - 34, "Hide edits", SMALL, { color: LOOK.text2 }));
  const button = drawButton({ label: undo, kind: "secondary", press });
  lay(own, "undo", button, w - button.w - 12, own.h - 40);
  return own;
};

const drawQuestion = ({ w = 336, title = "Build this storyboard?", text: detail = "", yes = "Approve", no = "Change it", press = 1 }) => {
  const inner = w - 30;
  const said = detail ? heightOf(detail, inner, SMALL) + 8 : 0;
  const own = part(w, 73 + said + 14);
  own.nodes.push(rect({ w, h: own.h, radius: 14, fill: LOOK.raised, stroke: { width: 1, color: LOOK.strong } }), line(15, 14, title, BODY, { weight: 500, w: inner }), detail !== "" && line(15, 42, detail, SMALL, { w: inner, color: LOOK.text2 }));
  const [first, second] = [drawButton({ label: yes, press }), drawButton({ label: no, kind: "quiet" })];
  lay(own, "yes", first, w - 15 - first.w, own.h - 42);
  lay(own, "no", second, w - 15 - first.w - second.w, own.h - 42);
  return own;
};

const drawReview = ({ w = 328, title = "Review", scores = {}, notes = [], time = LATER }) => {
  const own = part(w, 0);
  let y = 30;
  own.nodes.push(icon(notes.length ? "eye" : "check", 8, 9, { color: notes.length ? LOOK.warning : LOOK.ok }), line(24, 0, title, BODY, { weight: 500 }));
  Object.entries(scores).forEach(([name, score], i) => {
    const p = arrived(time, 0.08 * i);
    own.nodes.push(
      line(0, y, name[0].toUpperCase() + name.slice(1), SMALL, { color: LOOK.text2 }), rect({ x: 92, y: y + 6, w: w - 124, h: 4, radius: 2, fill: LOOK.active }),
      rect({ x: 92, y: y + 6, w: ((w - 124) * clamp(score, 0, 10) * p) / 10, h: 4, radius: 2, fill: score >= 7 ? LOOK.ok : score >= 5 ? LOOK.agent : LOOK.error }),
      line(w, y, formatNumber(score * p, Number.isInteger(score) ? 0 : 1), SMALL, { anchor: "top-right", tabular: true }),
    );
    spot(own, `score.${name}`, 0, y, w, 16);
    y += 24;
  });
  notes.forEach(({ text: said = "", time: when, image: source }, i) => {
    const high = Math.max(36, heightOf(said, w - 76, SMALL) + 18);
    own.nodes.push(group({ y: y + 4 }, [picture(source, 64, 36, 4), line(76, 0, said, SMALL, { w: w - 76, color: LOOK.text2 }), when !== undefined && line(76, high - 16, clock(when), SMALL, { color: LOOK.you, tabular: true })]));
    spot(own, `note.${i}`, 0, y + 4, w, high);
    y += high + 12;
  });
  own.h = y;
  return own;
};

const THREAD = {
  message: (item, w) => drawMessage({ w, text: item.message }),
  step: (item, w, time) => drawToolRow({ w, label: item.step, took: item.took, at: item.at, done: item.done, time }),
  note: (item, w) => {
    const own = part(w, 18);
    own.nodes.push(line(0, 0, item.note, BODY, { color: LOOK.text2 }));
    return own;
  },
  reply: (item, w, time) => {
    const own = part(w, heightOf(item.reply, w, CHAT));
    const said = item.at === undefined ? item.reply : typewriter(item.reply, time - item.at, 90);
    if (said) own.nodes.push(line(0, 0, said, CHAT, { w }));
    return own;
  },
  edits: (item, w) => drawChanges({ w, ...item }),
  review: (item, w, time) => drawReview({ w, ...item.review, time: time - (item.at ?? 0) }),
};
const drawAgent = ({ w = 360, h = 548, name = "Editor", items = [], composer = {}, ask, isBusy = false, time = LATER }) => {
  const own = part(w, h);
  const inner = w - 32;
  const below = drawComposer({ w: w - 24, isBusy, time, ...composer });
  const asked = ask && arrived(time, ask.at);
  const question = asked ? drawQuestion({ w: w - 24, ...ask }) : undefined;
  const floor = h - 12 - below.h - (question ? (question.h + 12) * asked : 0);
  const room = floor - 48 - 12;
  let y = 0;
  const laid = items.map((item, i) => {
    const kind = Object.keys(THREAD).find((known) => item[known] !== undefined);
    if (!kind) throw new TypeError(`ui.agent: item ${i} needs one of ${Object.keys(THREAD).join(", ")}`);
    const p = arrived(time, item.at);
    const one = THREAD[kind](item, inner, time);
    const placed = { i, one, p, x: kind === "message" ? inner - one.w : 0, y: y + 10 * (1 - p) };
    y += (one.h + (kind === "step" && items[i + 1]?.step ? 0 : 14)) * p;
    return placed;
  });
  const rise = Math.max(0, y - room);
  const thread = part(w, floor - 48);
  for (const { i, one, p, x, y: top } of laid) if (p > 0 && top - rise + one.h > 0) lay(thread, `${i}`, one, 16 + x, top - rise, { opacity: p });
  own.nodes.push(
    rect({ w, h, fill: LOOK.panel }), ellipse({ x: 17, y: 17, w: 7, h: 7, fill: isBusy ? LOOK.agent : LOOK.off }), picked(name, 32, 11, BODY, { weight: 500 }),
    line(w - 97, 12, "Plan", SMALL, { color: LOOK.off }), icon("square-pen", w - 50, 20), icon("ellipsis", w - 22, 20, { color: LOOK.text }),
    group({ y: 48, w, h: thread.h, clip: true }, thread.nodes),
  );
  for (const [inside, box] of Object.entries(thread.spots)) own.spots[`item.${inside}`] = { ...box, y: box.y + 48 };
  if (question) lay(own, "ask", question, 12, floor + 12 * (1 - asked), { opacity: asked });
  lay(own, "composer", below, 12, h - 12 - below.h);
  return own;
};

const drawStoryboard = ({ w = 620, title = "", facts = [], beats = [], status = "", time = LATER }) => {
  const own = part(w, 0);
  own.nodes.push(line(0, 0, title, [18, 24], { weight: 600, w }));
  let y = title ? heightOf(title, w, [18, 24], 600) + 12 : 0;
  for (const [name, said] of facts) {
    own.nodes.push(line(0, y, name, BODY, { color: LOOK.text2 }), oneLine(128, y, w - 128, said, BODY, { color: LOOK.text2 }));
    y += 24;
  }
  own.nodes.push(line(0, y + 16, "Storyboard", TITLE, { weight: 600 }), line(w, y + 18, status, SMALL, { color: LOOK.text2, anchor: "top-right" }));
  y += 52;
  beats.forEach(({ title: called = "", text: said = "", note = "", start, end, image: source, at }, i) => {
    const p = arrived(time, at);
    own.nodes.push(p > 0 && group({ y: y + 12 * (1 - p), opacity: p }, [
      picture(source, 128, 72, 4), line(144, 0, called, BODY, { weight: 500 }), line(144, 20, said, BODY, { color: LOOK.text2, w: w - 250 }), line(144, 40, note, SMALL, { color: LOOK.text3 }),
      start !== undefined && line(w, 0, `${clock(start)} to ${clock(end ?? start)}`, SMALL, { color: LOOK.text2, anchor: "top-right", tabular: true }),
    ]));
    spot(own, `beat.${i}`, 0, y, w, 72);
    y += 92;
  });
  own.h = y - 20;
  return own;
};

const drawInspector = ({ w = 296, h = 548, tab = "Inspector", sections = [] }) => {
  const own = part(w, h);
  own.nodes.push(rect({ w, h, fill: LOOK.panel }), line(16, 13, "Inspector", BODY, { weight: 500, color: tab === "Inspector" ? LOOK.text : LOOK.text2 }), line(90, 13, "History", BODY, { weight: 500, color: tab === "History" ? LOOK.text : LOOK.text2 }));
  let y = 46;
  for (const { title = "", rows = [], isOpen = true } of sections) {
    own.nodes.push(icon(isOpen ? "chevron-down" : "chevron-right", 20, y + 10, { size: 12 }), line(30, y, title, TITLE.map((size) => size - 1), { weight: 600 }));
    y += 32;
    for (const { label = "", value = "", amount, on, color } of isOpen ? rows : []) {
      own.nodes.push(line(30, y + 9, label, SMALL, { color: LOOK.text2, anchor: "left" }));
      if (on !== undefined) own.nodes.push(rect({ x: w - 48, y, w: 32, h: 18, radius: 9, fill: on ? LOOK.you : LOOK.segment }), ellipse({ x: w - (on ? 32 : 46), y: y + 2, w: 14, h: 14, fill: LOOK.white }));
      else own.nodes.push(line(w - 16, y + 9, value, SMALL, { anchor: "right", tabular: true }));
      if (amount !== undefined) {
        const long = w - 186;
        own.nodes.push(rect({ x: 118, y: y + 8, w: long, h: 2, radius: 1, fill: LOOK.off }), rect({ x: 118, y: y + 8, w: long * clamp(amount), h: 2, radius: 1, fill: LOOK.text }), ellipse({ x: 118 + long * clamp(amount), y: y + 9, w: 12, h: 12, anchor: "center", fill: LOOK.white }));
      }
      if (color) own.nodes.push(rect({ x: w - 36, y: y - 1, w: 20, h: 20, radius: 5, fill: color, stroke: { width: 1, color: LOOK.strong } }));
      spot(own, `row.${label}`, 16, y - 5, w - 32, 28);
      y += 28;
    }
    y += 12;
  }
  return own;
};

const drawMenu = ({ w = 220, items = [], active }) => {
  const own = part(w, 0);
  let y = 5;
  const rows = items.map((item) => {
    const top = y;
    y += item === "-" ? 9 : 28;
    if (item === "-") return rect({ x: 5, y: top + 4, w: w - 10, h: 1, fill: LOOK.border });
    const { label = "", icon: sign, keys: stroke = "", isDanger } = typeof item === "string" ? { label: item } : item;
    const color = isDanger ? LOOK.error : LOOK.text;
    spot(own, `item.${label}`, 5, top, w - 10, 28);
    return [
      label === active && rect({ x: 5, y: top, w: w - 10, h: 28, radius: 6, fill: LOOK.active }), sign && icon(sign, 20, top + 14, { size: 14, color: isDanger ? LOOK.error : LOOK.text2 }),
      line(sign ? 34 : 14, top + 14, label, BODY, { anchor: "left", color }), line(w - 14, top + 14, stroke, SMALL, { anchor: "right", color: LOOK.text3 }),
    ];
  });
  own.h = y + 5;
  own.nodes.push(rect({ w, h: own.h, radius: 10, fill: LOOK.popover, stroke: { width: 1, color: LOOK.strong }, shadow: { y: 12, blur: 32, color: "#00000080" } }), rows);
  return own;
};

const QUALITIES = [["Draft", "For a quick look", "720p"], ["Standard", "For sharing anywhere", "1080p"], ["High", "The best copy", "1080p"]];
const drawExport = ({ frame, file = "Film", length: seconds = 0, quality = "Standard", progress: share, status, details = "", press = 1, rows = [["Loudness", "Normal, −14 LUFS"], ["Captions", "Burned in"], ["Subtitles file", "None"]] }) => {
  const own = part(880, 598);
  own.nodes.push(
    rect({ w: 880, h: 598, radius: 14, fill: LOOK.sheet, stroke: { width: 1, color: LOOK.border }, shadow: { y: 24, blur: 80, color: "#00000099" } }), line(25, 19, "Export", TITLE, { weight: 600 }), icon("x", 849, 29),
    group({ x: 25, y: 57 }, [picture(frame, 464, 261, 4)]),
    picked("Whole timeline", 25, 336, BODY, { weight: 500 }), line(489, 336, clock(seconds), BODY, { anchor: "top-right", color: LOOK.text2 }),
    rect({ x: 25, y: 374, w: 464, h: 32, radius: 6, fill: LOOK.raised }), line(36, 381, file, BODY), line(476, 382, "Movies", SMALL, { anchor: "top-right", color: LOOK.text2 }), icon("folder", 418, 390, { size: 14 }), line(400, 382, ".mp4", SMALL, { anchor: "top-right", color: LOOK.text2 }),
  );
  QUALITIES.forEach(([name, what, size], i) => {
    const y = 57 + 48 * i;
    const isPicked = name === quality;
    own.nodes.push(
      isPicked && rect({ x: 519, y: y - 1, w: 336, h: 46, radius: 8, fill: LOOK.active }),
      ellipse({ x: 531, y: y + 14, w: 16, h: 16, stroke: { width: 1.2, color: isPicked ? LOOK.you : "#6e6e6e" } }), isPicked && ellipse({ x: 535, y: y + 18, w: 8, h: 8, fill: LOOK.you }),
      line(557, y + 5, name, BODY, { weight: 500 }), line(557, y + 23, what, SMALL, { color: LOOK.text2 }), line(843, y + 5, size, SMALL, { anchor: "top-right" }),
    );
    spot(own, name.toLowerCase(), 519, y - 1, 336, 46);
  });
  own.nodes.push(rect({ x: 531, y: 212, w: 312, h: 1, fill: LOOK.border }), rows.map(([name, value], i) => [line(531, 230 + 33 * i, name, BODY), line(843, 230 + 33 * i, value, BODY, { anchor: "top-right", color: LOOK.text2 })]));
  if (share !== undefined) {
    const isDone = share >= 1;
    own.nodes.push(
      line(25, 480, [{ text: `${file}.mp4`, weight: 500 }, { text: `   ${status ?? (isDone ? "Saved" : `${Math.round(100 * clamp(share))}%`)}`, color: LOOK.text2 }], SMALL, { tabular: true }),
      rect({ x: 25, y: 501, w: 830, h: 2, radius: 1, fill: LOOK.active }), rect({ x: 25, y: 501, w: 830 * clamp(share), h: 2, radius: 1, fill: isDone ? LOOK.ok : LOOK.you }),
    );
    spot(own, "progress", 25, 478, 830, 26);
  }
  own.nodes.push(rect({ y: 537, w: 880, h: 1, fill: LOOK.border }), line(25, 559, details, SMALL, { color: LOOK.text2 }), line(733, 558, "Cancel", BODY, { anchor: "top-right", color: LOOK.text2 }));
  lay(own, "export", drawButton({ w: 105, press }), 750, 553);
  return own;
};

const drawEditor = ({ w = 1440, h = 900, radius = 12, title, view, exportLabel, press, library = {}, viewer = {}, agent = {}, inspector, timeline = {}, export: sheet, time = LATER }) => {
  const own = part(w, h);
  const low = timeline ? timeline.h ?? 308 : 0;
  const high = h - 44 - low;
  const [left, right] = [library ? 296 : 0, agent || inspector ? 360 : 0];
  lay(own, "topBar", drawTopBar({ w, title, view, exportLabel, press }), 0, 0);
  if (library) lay(own, "library", drawLibrary({ h: high, time, ...library }), 0, 44);
  lay(own, "viewer", drawViewer({ w: w - left - right, h: high, time: timeline?.playhead ?? 0, ...viewer }), left, 44);
  if (inspector) lay(own, "inspector", drawInspector({ w: right, h: high, ...inspector }), w - right, 44);
  else if (agent) lay(own, "agent", drawAgent({ h: high, time, ...agent }), w - right, 44);
  if (timeline) lay(own, "timeline", drawTimeline({ w, h: low, time, ...timeline }), 0, h - low);
  if (sheet) {
    const p = arrived(time, sheet.at);
    const [wide, tall] = [880, 598];
    own.nodes.push(rect({ w, h, fill: "#0000008c", opacity: p }));
    lay(own, "export", drawExport(sheet), (w - wide) / 2, (h - tall) / 2 + 16 * (1 - p), { opacity: p });
  }
  own.nodes = [group({ w, h, clip: { radius } }, own.nodes), radius > 0 && rect({ w, h, radius, stroke: { width: 1, color: LOOK.strong } })];
  return own;
};

const POINTER = "M0 0L0 17.2L4 13.6L6.6 19.6L9.6 18.3L7 12.5L12.3 12.5Z";
const drawCursor = ({ size = 28, press: _press, button: _button, agent, color = LOOK.agent }) => {
  const own = part(0, 0);
  const drawn = agent === undefined ? { fill: "#000000", stroke: { width: 1.4, color: LOOK.white } } : { fill: color, stroke: { width: 1.2, color: LOOK.onWhite } };
  own.nodes.push(group({ scale: size / 20 }, [path({ d: POINTER, ...drawn, shadow: { y: 1.5, blur: 3, color: "#00000066" } })]));
  if (agent) {
    const wide = widthOf(agent, SMALL, 600) + 16;
    own.nodes.push(group({ x: size * 0.7, y: size }, [rect({ w: wide, h: 22, radius: 11, fill: color }), line(wide / 2, 11, agent, SMALL, { weight: 600, color: "#1a1304", anchor: "center" })]));
  }
  return own;
};

const drawIcon = ({ icon: name = "film", size = 16, color = LOOK.text }) => {
  const own = part(size, size);
  own.nodes.push(icon(name, size / 2, size / 2, { size, color }));
  return own;
};

const PARTS = {
  editor: drawEditor, topBar: drawTopBar, library: drawLibrary, viewer: drawViewer, timeline: drawTimeline, agent: drawAgent, composer: drawComposer, message: drawMessage,
  toolRow: drawToolRow, changes: drawChanges, question: drawQuestion, review: drawReview, storyboard: drawStoryboard, inspector: drawInspector, menu: drawMenu, export: drawExport,
  button: drawButton, cursor: drawCursor, icon: drawIcon,
};
const FIELDS = {
  editor: "w h radius title view exportLabel press library viewer agent inspector timeline export time",
  topBar: "w title view exportLabel press",
  library: "w h title tab media time",
  viewer: "w h frame canvas time fps isPlaying press",
  timeline: "w h clips tracks playhead seconds fps time length",
  agent: "w h name items composer ask isBusy time",
  composer: "w placeholder model effort mode isBusy isFocused press time text typeAt perSecond sendAt caret",
  message: "w text",
  toolRow: "w label took at done time",
  changes: "w title edits undo press",
  question: "w title text yes no press",
  review: "w title scores notes time",
  storyboard: "w title facts beats status time",
  inspector: "w h tab sections",
  menu: "w items active",
  export: "frame file length quality progress status details press rows",
  button: "label kind press icon w",
  cursor: "size press button agent color",
  icon: "icon size color",
};
const AROUND = ["id", "at", "out", "x", "y", "scale", "anchor", "opacity", "rotate", "rotateX", "rotateY", "perspective", "blur", "glow", "blend"];

const ownPart = (name, props = {}) => {
  if (typeof props !== "object" || props === null || Array.isArray(props)) throw new TypeError(`ui.${name} takes one object`);
  const inside = Object.fromEntries(Object.entries(props).filter(([field]) => !AROUND.includes(field)));
  const known = FIELDS[name].split(" ");
  const strange = Object.keys(inside).find((field) => !known.includes(field) && field !== "time");
  if (strange) throw new TypeError(`ui.${name} has no field ${JSON.stringify(strange)}: it has ${known.join(", ")}`);
  return PARTS[name](inside);
};
const partNode = (name) => (props = {}) => {
  const own = ownPart(name, props);
  const around = Object.fromEntries(Object.entries(props).filter(([field]) => AROUND.includes(field)));
  return group({ ...around, w: own.w, h: own.h }, own.nodes);
};

const frameOf = (name, props = {}, inside) => {
  if (!PARTS[name]) throw new TypeError(`ui has no part ${JSON.stringify(name)}: it has ${Object.keys(PARTS).join(", ")}`);
  const own = ownPart(name, props);
  const box = inside === undefined ? { x: 0, y: 0, w: own.w, h: own.h } : own.spots[inside];
  if (!box) throw new TypeError(`ui.${name} has nothing called ${JSON.stringify(inside)}: it has ${Object.keys(own.spots).join(", ")}`);
  const { x = 0, y = 0, scale = 1, anchor = "top-left" } = props;
  const [ax, ay] = Array.isArray(anchor) ? anchor : ANCHORS[anchor] ?? ANCHORS["top-left"];
  const [sx, sy] = Array.isArray(scale) ? scale : [scale, scale];
  return { x: x + (box.x - ax * own.w) * sx, y: y + (box.y - ay * own.h) * sy, w: box.w * sx, h: box.h * sy };
};

export const ui = { ...Object.fromEntries(Object.keys(PARTS).map((name) => [name, partNode(name)])), frame: frameOf, colors: LOOK };
