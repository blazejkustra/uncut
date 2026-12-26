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

/** Mistakes a compositor could make, one at a time in a copy of its source. */
export const PICTURE_FAULTS: ReadonlyArray<PictureFault> = [
  { name: "wrong matrix: BT.601 for BT.709", file: COLOUR, find: "const BT709: Luma = Luma(0.2126, 0.0722);", replace: "const BT709: Luma = Luma(0.299, 0.114);", caughtBy: "video-plain" },
  { name: "wrong range: limited read as full", file: COLOUR, find: "Some(if is_full_range {", replace: "Some(if is_full_range || bits == 8 {", caughtBy: "video-plain" },
  { name: "wrong order: the top layer first", file: COMPOSITOR, find: "for layer in &plan.layers {", replace: "for layer in plan.layers.iter().rev() {", caughtBy: "video-half-opacity" },
  {
    name: "half a pixel to the right",
    file: FOOTAGE_SHADER,
    find: "let at = (position.x + values.column - values.content.x) * ratio;",
    replace: "let at = (position.x + values.column - values.content.x - 0.5) * ratio;",
    caughtBy: "video-plain",
  },
  { name: "opacity in the wrong space: read as light", file: "uncut-render/src/shaders/cover.wgsl", find: "return share * cover.opacity;", replace: "return share * pow(cover.opacity, 2.2);", caughtBy: "video-half-opacity" },
  { name: "colour samples in the middle", file: FOOTAGE, find: "const FIRST_COLOUR: (f64, f64) = (0.5, 1.0);", replace: "const FIRST_COLOUR: (f64, f64) = (1.0, 1.0);", caughtBy: "video-contain" },
  { name: "HDR shown without tone mapping", file: COLOUR, find: "Some(hdr) => Tone::Hdr(hdr),", replace: "Some(_) => Tone::Keep,", caughtBy: "video-hlg" },
  { name: "the display of an HDR film is ignored", file: FOOTAGE, find: "mastering_peak: frame.mastering_peak,", replace: "mastering_peak: None,", caughtBy: "video-pq-mastered" },
  { name: "a frame late", file: "uncut-engine/src/plan.rs", find: "seconds: visual.source,", replace: "seconds: visual.source + 1.0 / 30.0,", caughtBy: "video-speed-ramp" },
  { name: "round corners are left out", file: COMPOSITOR, find: "let radius = round(clip_box.radius * across.min(down));", replace: "let radius = 0.0 * across.min(down);", caughtBy: "video-cover-rounded" },
  { name: "a half transparent still is laid as if it were solid", file: FOOTAGE, find: "has_alpha: u32::from(footage.alpha != Alpha::Opaque),", replace: "has_alpha: 0,", caughtBy: "still-clear" },
  { name: "texts 4 px lower", file: PAINTER, find: "y: glyph.y - lift as f32,", replace: "y: glyph.y - lift as f32 + 4.0,", caughtBy: "text-title" },
  { name: "texts without their extra weight", file: PAINTER, find: "let growth = growth + bold;", replace: "let growth = growth * 0.0 + bold;", caughtBy: "text-big-title" },
];
