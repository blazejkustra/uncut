import { EFFECT_FAULTS } from "./effects.ts";

export interface PictureFault {
  readonly name: string;
  /** Under native-app/crates. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
  /** The case that has to notice, or a part of its name. */
  readonly caughtBy: string;
}

const COLOUR = "uncut-render/src/colour.rs";
const COMPOSITOR = "uncut-render/src/compositor.rs";
const FOOTAGE = "uncut-render/src/footage.rs";
const FOOTAGE_SHADER = "uncut-render/src/shaders/footage.wgsl";
const PAINTER = "uncut-render/src/painter/mod.rs";
const LOOKS = "uncut-scene/src/looks.rs";
const SCRIPT_LIBRARY = "uncut-script/src/library/uncut.js";
const COMPONENTS = "uncut-components/src/drawn";

/** Mistakes a compositor could make, one at a time in a copy of its source. */
export const PICTURE_FAULTS: ReadonlyArray<PictureFault> = [
  {
    name: "wrong matrix: BT.601 for BT.709",
    file: COLOUR,
    find: "const BT709: Luma = Luma(0.2126, 0.0722);",
    replace: "const BT709: Luma = Luma(0.299, 0.114);",
    caughtBy: "video-plain",
  },
  {
    name: "wrong range: limited read as full",
    file: COLOUR,
    find: "Some(if is_full_range {",
    replace: "Some(if is_full_range || bits == 8 {",
    caughtBy: "video-plain",
  },
  {
    name: "wrong order: the top layer first",
    file: COMPOSITOR,
    find: "for layer in &plan.layers {",
    replace: "for layer in plan.layers.iter().rev() {",
    caughtBy: "still-clear",
  },
  {
    name: "half a pixel to the right",
    file: FOOTAGE_SHADER,
    find: "let place = (position.x + values.column - values.content.x) * ratio;",
    replace: "let place = (position.x + values.column - values.content.x - 0.5) * ratio;",
    caughtBy: "video-plain",
  },
  {
    name: "opacity in the wrong space: read as light",
    file: "uncut-render/src/shaders/cover.wgsl",
    find: "return share * cover.opacity;",
    replace: "return share * pow(cover.opacity, 2.2);",
    caughtBy: "video-half-opacity",
  },
  {
    name: "colour samples in the middle",
    file: FOOTAGE,
    find: "const FIRST_COLOUR: (f64, f64) = (0.5, 1.0);",
    replace: "const FIRST_COLOUR: (f64, f64) = (1.0, 1.0);",
    caughtBy: "video-contain",
  },
  { name: "HDR shown without tone mapping", file: COLOUR, find: "Some(hdr) => Tone::Hdr(hdr),", replace: "Some(_) => Tone::Keep,", caughtBy: "video-hlg" },
  {
    name: "the display of an HDR film is ignored",
    file: FOOTAGE,
    find: "mastering_peak: frame.mastering_peak,",
    replace: "mastering_peak: None,",
    caughtBy: "video-pq-mastered",
  },
  {
    name: "a frame late",
    file: "uncut-engine/src/plan.rs",
    find: "seconds: visual.source,",
    replace: "seconds: visual.source + 1.0 / 30.0,",
    caughtBy: "video-speed-ramp",
  },
  {
    name: "round corners are left out",
    file: "uncut-render/src/ground.rs",
    find: "let radius = round(clip_box.radius * across.min(down));",
    replace: "let radius = 0.0 * across.min(down);",
    caughtBy: "video-cover-rounded",
  },
  {
    name: "a half transparent still is laid as if it were solid",
    file: FOOTAGE,
    find: "has_alpha: u32::from(footage.alpha != Alpha::Opaque),",
    replace: "has_alpha: 0,",
    caughtBy: "still-clear",
  },
  { name: "texts 4 px lower", file: PAINTER, find: "y: glyph.y - lift as f32,", replace: "y: glyph.y - lift as f32 + 4.0,", caughtBy: "text-title" },
  {
    name: "texts without their extra weight",
    file: PAINTER,
    find: "Diagonal2::new(growth + bold, growth * run.lift + bold)",
    replace: "Diagonal2::new(bold, bold)",
    caughtBy: "text-big-title",
  },
  {
    name: "a spring that swings longer",
    file: SCRIPT_LIBRARY,
    find: '"spring.settle": [170, 20],',
    replace: '"spring.settle": [170, 12],',
    caughtBy: "kinetic-text",
  },
  {
    name: "keys that move without their curve",
    file: SCRIPT_LIBRARY,
    find: "easing(to.ease ?? curve ?? ease.inOut)(share)",
    replace: "share",
    caughtBy: "map-route",
  },
  {
    name: "a graphic shows its last picture again",
    file: "uncut-script/src/script.rs",
    find: "Some((last, list)) if last == nodes => list,",
    replace: "Some((last, list)) if last.len() == nodes.len() => list,",
    caughtBy: "counter",
  },
  { name: "shadows of boxes twice as soft", file: LOOKS, find: "let sigma = shadow.blur / 2.0;", replace: "let sigma = shadow.blur;", caughtBy: "quote-card" },
  {
    name: "texts of components stand on the nearest pixel, where browsers round down",
    file: "uncut-scene/src/on_pixels.rs",
    find: "(line.exact_baseline + EXACT).floor()",
    replace: "(line.exact_baseline + EXACT).round()",
    caughtBy: "70",
  },
  {
    name: "words that a script moves jump from pixel to pixel",
    file: "uncut-scene/src/on_pixels.rs",
    find: "let Some(offset) = self.offset(place) else {\n            return Vec2::ZERO;",
    replace: "let Some(offset) = (Self { is_kept: true, ..self }).offset(place) else {\n            return Vec2::ZERO;",
    caughtBy: "kinetic-text",
  },
  {
    name: "a progress bar is full a second early",
    file: `${COMPONENTS}/progress_bar.rs`,
    find: "(draw.duration - 1.0)",
    replace: "(draw.duration - 1.0 - draw.fps)",
    caughtBy: "progress-bar",
  },
  {
    name: "a sticker leans the other way",
    file: `${COMPONENTS}/sticker.rs`,
    find: "pose.turn = tilt * back_out(share);",
    replace: "pose.turn = -tilt * back_out(share);",
    caughtBy: "sticker",
  },
  {
    name: "bars of a chart without their colour",
    file: `${COMPONENTS}/chart.rs`,
    find: "let color = if bar.has_accent {",
    replace: "let color = if !bar.has_accent {",
    caughtBy: "chart",
  },
  {
    name: "what moves in a component stays between its old pixels",
    file: "uncut-scene/src/on_pixels.rs",
    find: "let pixels = self.pixels * Affine::translate(whole) * around.inverse() * place;",
    replace: "let pixels = self.pixels;",
    caughtBy: "quote-card",
  },
  {
    name: "a component keeps still while its item moves",
    file: "uncut-components/src/lib.rs",
    find: "let shift = [motion.dx, motion.dy];",
    replace: "let shift = [0.0 * motion.dx, 0.0 * motion.dy];",
    caughtBy: "moves-slide",
  },
  ...EFFECT_FAULTS,
];
