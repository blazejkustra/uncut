const host = globalThis.__host;
delete globalThis.__host;

const node = (kind) => (props, children) =>
  Array.isArray(props) && children === undefined ? [kind, {}, props] : [kind, props ?? {}, children];

export const group = node(0);
export const row = node(1);
export const column = node(2);
export const rect = node(3);
export const ellipse = node(4);
export const path = node(5);
export const arc = node(6);
const plainText = node(7);
export const image = node(8);
export const svg = node(9);
export const footage = node(10);
export const shader = node(11);
export const component = node(12);
export const confetti = node(13);
export const particles = node(14);
export const scene3d = node(15);
export const globe = node(16);
export const group3d = node(17);
export const box3d = node(18);
export const plane3d = node(19);
export const sphere3d = node(20);
export const cylinder3d = node(21);
export const ring3d = node(22);
const plainText3d = node(23);
export const path3d = node(24);

const words = (content) => content.split(/\s+/).filter((word) => word !== "");
const contentOf = (content) =>
  (Array.isArray(content) ? content : [content ?? ""]).map((run) => String(run?.text ?? run)).join("");
const parts = (make, pieces, field) => {
  if (make === undefined || make === null) return undefined;
  if (typeof make !== "function") throw new TypeError(`text.${field} must be a function: ${field}: (i, part, count) => ({ y: 10 })`);
  return pieces.map((piece, i) => make(i, piece, pieces.length));
};

export const text = (props, extra) => {
  if (typeof props !== "object" || props === null || Array.isArray(props)) {
    throw new TypeError('text takes one object: text({ text: "Hello", size: 48 })');
  }
  const made = plainText(props, extra);
  if (!props.words && !props.chars) return made;
  const content = contentOf(props.text);
  made.push(parts(props.words, words(content), "words"), parts(props.chars, host.graphemes(content), "chars"));
  return made;
};

export const text3d = (props, extra) => {
  if (typeof props !== "object" || props === null || Array.isArray(props)) {
    throw new TypeError('text3d takes one object: text3d({ text: "Hello", size: 0.5, depth: 0.1 })');
  }
  const made = plainText3d(props, extra);
  if (props.chars) made.push(undefined, parts(props.chars, host.graphemes(contentOf(props.text)), "chars"));
  return made;
};

const number = (value, name) => {
  if (typeof value !== "number" || !Number.isFinite(value)) throw new TypeError(`${name} must be a finite number, got ${value}`);
  return value;
};

export const clamp = (value, low = 0, high = 1) => Math.min(high, Math.max(low, value));

export const ease = {
  linear: (p) => p,
  in: (p) => p ** 3,
  out: (p) => 1 - (1 - p) ** 3,
  inOut: (p) => (p < 0.5 ? 4 * p ** 3 : 1 - (2 - 2 * p) ** 3 / 2),
  glide: (p) => {
    const share = clamp(p);
    return share * share * (6 - 8 * share + 3 * share * share);
  },
  back: (p) => 1 + 2.70158 * (p - 1) ** 3 + 1.70158 * (p - 1) ** 2,
};

const easing = (wanted) => {
  if (wanted === undefined) return ease.linear;
  if (typeof wanted === "function") return wanted;
  const named = typeof wanted === "string" ? ease[wanted.replace(/^ease\./, "")] : undefined;
  if (named) return named;
  throw new TypeError(`unknown ease ${JSON.stringify(wanted)}: use ease.${Object.keys(ease).join(", ease.")}`);
};

export const mix = (from, to, share) => {
  if (typeof from === "number" && typeof to === "number") return from + (to - from) * share;
  if (Array.isArray(from) && Array.isArray(to)) {
    return to.length === 0 ? from : from.map((value, i) => mix(value, to[i % to.length], share));
  }
  if (typeof from === "string" && typeof to === "string") return host.mixColor(from, to, share);
  if (from && to && typeof from === "object" && typeof to === "object") {
    return Object.fromEntries(Object.keys(from).map((key) => [key, mix(from[key], to[key], share)]));
  }
  throw new TypeError(`mix can't go from ${JSON.stringify(from)} to ${JSON.stringify(to)}`);
};

export const progress = (t, start, length, curve) => {
  const passed = number(t, "t") - number(start, "start");
  const share = number(length, "length") > 0 ? clamp(passed / length) : Number(passed >= 0);
  return easing(curve)(share);
};

const SPRINGS = {
  spring: [170, 20],
  "spring.snap": [400, 36],
  "spring.settle": [170, 20],
  "spring.land": [220, 17],
  "spring.bounce": [300, 9],
  "spring.calm": [90, 18],
};

export const spring = (t, preset = "spring.settle") => {
  number(t, "t");
  if (typeof preset !== "string") {
    const { stiffness = 170, damping = 20, mass = 1, velocity = 0 } = preset;
    return host.spring(t, stiffness, damping, mass, velocity);
  }
  const known = SPRINGS[preset] ?? SPRINGS[`spring.${preset}`];
  if (!known) throw new TypeError(`unknown spring ${JSON.stringify(preset)}: use snap, settle, land, bounce or calm`);
  return host.spring(t, known[0], known[1], 1, 0);
};

export const springs = (t, stops, preset) => {
  const steps = stops.slice(1).map((stop, i) => [stop.value - stops[i].value, spring(t - stop.at, stop.spring ?? preset)]);
  return steps.reduce((sum, [change, share]) => sum + change * share, stops[0].value);
};

const valueOf = ({ at: _at, ease: _ease, value, ...fields }) => (value === undefined ? fields : value);

export const keys = (t, stops, curve) => {
  number(t, "t");
  const isStop = (stop) => typeof stop === "object" && stop !== null && !Array.isArray(stop);
  if (!Array.isArray(stops) || stops.length === 0 || !stops.every(isStop)) throw new TypeError("keys needs a list: [{ at: 0, value: 0 }, { at: 1, value: 5 }]");
  const next = stops.findIndex((stop) => number(stop.at, "at") > t);
  if (next === 0) return valueOf(stops[0]);
  if (next === -1) return valueOf(stops[stops.length - 1]);
  const [from, to] = [stops[next - 1], stops[next]];
  const share = (t - from.at) / (to.at - from.at);
  return mix(valueOf(from), valueOf(to), easing(to.ease ?? curve ?? ease.inOut)(share));
};

const hash = (seed) => {
  if (typeof seed === "number") return (Math.floor(seed) ^ 0x9e3779b9) >>> 0;
  let state = 0x811c9dc5;
  for (let i = 0; i < String(seed).length; i++) state = Math.imul(state ^ String(seed).charCodeAt(i), 0x01000193) >>> 0;
  return state;
};

export const random = (seed = 1) => {
  let state = hash(seed);
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
  next.range = (low, high) => low + (high - low) * next();
  next.int = (low, high) => Math.floor(low + (high - low + 1) * next());
  next.pick = (list) => list[Math.floor(next() * list.length)];
  return next;
};

const lattice = (x, y, seed) => {
  let mixed = Math.imul(x | 0, 0x27d4eb2d) ^ Math.imul(y | 0, 0x165667b1) ^ hash(seed);
  mixed = Math.imul(mixed ^ (mixed >>> 15), 0x85ebca6b);
  mixed = Math.imul(mixed ^ (mixed >>> 13), 0xc2b2ae35);
  return ((mixed ^ (mixed >>> 16)) >>> 0) / 4294967296;
};

export const noise = (x, y = 0, seed = 1) => {
  const [column, line] = [Math.floor(x), Math.floor(y)];
  const smooth = (share) => share * share * (3 - 2 * share);
  const [across, down] = [smooth(x - column), smooth(y - line)];
  const between = (at) => mix(lattice(column, at, seed), lattice(column + 1, at, seed), across);
  return 2 * mix(between(line), between(line + 1), down) - 1;
};

export const typewriter = (content, t, perSecond = 30) =>
  host.graphemes(String(content)).slice(0, Math.max(0, Math.floor(t * perSecond))).join("");

export const formatNumber = (value, digits = 0) => {
  const [whole, part] = Math.abs(number(value, "value")).toFixed(digits).split(".");
  const sign = value < 0 && Number(value.toFixed(digits)) !== 0 ? "-" : "";
  return sign + whole.replace(/\B(?=(\d{3})+$)/g, ",") + (part ? `.${part}` : "");
};

export const countUp = (value, t, { from = 0, start = 0, length = 1.2, digits = 0, ease: curve = ease.out } = {}) =>
  formatNumber(mix(from, value, progress(t, start, length, curve)), digits);

export const measure = (content, style = {}) => {
  const [w, h, lines, baseline, xHeight, capHeight] = host.measure(plainText({ ...style, text: content }));
  return { w, h, lines, baseline, xHeight, capHeight };
};

export const textPoints = (content, { count = 1000, seed = 1, ...style } = {}) =>
  host.textPoints(plainText({ ...style, text: content }), number(count, "count"), hash(seed));

const ANCHORS = {
  center: [0.5, 0.5], top: [0.5, 0], bottom: [0.5, 1], left: [0, 0.5], right: [1, 0.5],
  "top-left": [0, 0], "top-right": [1, 0], "bottom-left": [0, 1], "bottom-right": [1, 1],
};

export const globePoint = (props, place, lift = 0) => {
  const { x = 0, y = 0, r = 300, rotation = 0, speed = 0, tilt = 18, time, scale = 1, rotate = 0, anchor = "center" } = props;
  if (!Array.isArray(place) || place.length !== 2) throw new TypeError("globePoint needs a place: [latitude, longitude]");
  const seen = host.globePoint([r, rotation, speed, tilt, time ?? NaN], [...place, lift]);
  const [ax, ay] = Array.isArray(anchor) ? anchor : ANCHORS[anchor] ?? ANCHORS.center;
  const [sx, sy] = Array.isArray(scale) ? scale : [scale, scale];
  const [dx, dy] = [(seen[0] + (1 - 2 * ax) * r) * sx, (seen[1] + (1 - 2 * ay) * r) * sy];
  const [sin, cos] = [Math.sin((rotate * Math.PI) / 180), Math.cos((rotate * Math.PI) / 180)];
  return { x: x + dx * cos - dy * sin, y: y + dx * sin + dy * cos, front: seen[2] };
};

const GLIDE_PEAK = 1.78;
const glideLength = (from, to, { length, height }) => {
  if (length !== undefined) return length;
  const push = (GLIDE_PEAK * Math.abs(Math.log(to.zoom / from.zoom))) / 1.2;
  const pan = height ? (GLIDE_PEAK * Math.hypot(to.x - from.x, to.y - from.y) * Math.max(from.zoom, to.zoom)) / (1.3 * height) : 0;
  return Math.min(2, Math.max(0.75, push, pan));
};

const cameraAt = (t, stops, options = {}) => {
  let last = { x: 0, y: 0, zoom: 1 };
  const full = stops.map((stop) => (last = { x: stop.x ?? last.x, y: stop.y ?? last.y, zoom: stop.zoom ?? last.zoom }));
  let { x, y } = full[0];
  let closeness = Math.log(full[0].zoom);
  for (let i = 1; i < full.length; i++) {
    const [from, to] = [full[i - 1], full[i]];
    const share = progress(t, stops[i].at, stops[i].length ?? glideLength(from, to, options), ease.glide);
    x += (to.x - from.x) * share;
    y += (to.y - from.y) * share;
    closeness += Math.log(to.zoom / from.zoom) * share;
  }
  return { x, y, zoom: Math.exp(closeness) };
};

const cameraFrame = (box, { width, height, fit = false, pad = 0, safe = 0, align = [0.5, 0.5], keep }) => {
  const free = fit ? 2 * safe : 0;
  const across = (width - free) / Math.max(1, box.w + 2 * pad);
  const down = (height - free) / Math.max(1, box.h + 2 * pad);
  let zoom = fit ? Math.min(across, down) : Math.max(across, down);
  if (keep) zoom = Math.min(zoom, (width - 2 * safe) / Math.max(1, keep.w), (height - 2 * safe) / Math.max(1, keep.h));
  const [seenW, seenH] = [width / zoom, height / zoom];
  const x = box.x + (fit ? box.w / 2 : seenW / 2 + (box.w - seenW) * align[0]);
  const y = box.y + (fit ? box.h / 2 : seenH / 2 + (box.h - seenH) * align[1]);
  if (!keep) return { x, y, zoom };
  const [roomX, roomY] = [(width / 2 - safe) / zoom, (height / 2 - safe) / zoom];
  return {
    x: clamp(x, keep.x + keep.w - roomX, keep.x + roomX),
    y: clamp(y, keep.y + keep.h - roomY, keep.y + roomY),
    zoom,
  };
};

export const camera = {
  at: cameraAt,
  frame: cameraFrame,
  look: ({ x, y, zoom }, width, height) => ({ x: width / 2 - x * zoom, y: height / 2 - y * zoom, scale: zoom }),
  toScreen: ({ x, y, zoom }, point, width, height) => [(point[0] - x) * zoom + width / 2, (point[1] - y) * zoom + height / 2],
};

const PRESS = { rest: 0.1, lead: 0.03, down: 0.09, hold: 0.02, up: 0.13 };
const TRAVEL = 0.35;

const pressAt = (t, click) => {
  const start = click - PRESS.lead;
  const release = start + PRESS.down + PRESS.hold;
  return progress(t, start, PRESS.down, ease.inOut) - progress(t, release, PRESS.up, ease.inOut);
};

export const cursorPath = (t, stops, { travel = TRAVEL, bend = 0.08 } = {}) => {
  let { x, y } = stops[0];
  let press = stops[0].click === undefined ? 0 : pressAt(t, stops[0].click);
  for (let i = 1; i < stops.length; i++) {
    const [from, to] = [stops[i - 1], stops[i]];
    const arrive = to.click === undefined ? number(to.at, "at") + travel : to.click - PRESS.lead - PRESS.rest;
    const leave = Math.max(arrive - travel, from.click === undefined ? -Infinity : from.click - PRESS.lead + PRESS.down + PRESS.hold);
    const p = clamp((t - leave) / Math.max(0.12, arrive - leave));
    if (p <= 0) break;
    const share = ease.out(0.5 * p * p * (3 - 2 * p) + 0.5 * p);
    const bow = bend * Math.sin(Math.PI * share);
    x = from.x + (to.x - from.x) * share - (to.y - from.y) * bow;
    y = from.y + (to.y - from.y) * share + (to.x - from.x) * bow;
    if (to.click !== undefined) press = Math.max(press, pressAt(t, to.click));
  }
  return { x, y, press, scale: 1 - 0.15 * press, button: 1 - 0.05 * press };
};
