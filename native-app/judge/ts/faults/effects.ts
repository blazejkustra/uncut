import type { PictureFault } from "./pictures.ts";

const COVER = "uncut-render/src/shaders/cover.wgsl";
const FINISH = "uncut-render/src/effects/finish.rs";
const FINISH_SHADER = "uncut-render/src/shaders/finish.wgsl";
const FOOTAGE_SHADER = "uncut-render/src/shaders/footage.wgsl";
const GRAIN = "uncut-render/src/effects/grain.rs";
const LAYING = "uncut-render/src/effects/mod.rs";
const PLATE = "uncut-render/src/effects/plate.rs";
const PLATE_SHADER = "uncut-render/src/shaders/plate.wgsl";
const RECIPE = "uncut-render/src/effects/recipe.rs";
const TREATMENTS = "uncut-engine/src/treatments.rs";
const WORKSHOP = "uncut-render/src/workshop.rs";

/** Mistakes in transitions, effects, masks, blend modes and colour tables. */
export const EFFECT_FAULTS: ReadonlyArray<PictureFault> = [
  { name: "a wipe from the wrong side", file: COVER, find: "case 1u: { return share * size.x - at.x; }", replace: "case 1u: { return at.x - (1.0 - share) * size.x; }", caughtBy: "transition-wipe-early" },
  { name: "an iris that doesn't reach the corners", file: COVER, find: "case 5u: { return share * length(middle) - radius; }", replace: "case 5u: { return share * middle.x - radius; }", caughtBy: "transition-iris-early" },
  { name: "a clock that turns the other way", file: COVER, find: "let turned = atan2(from_middle.x, -from_middle.y);", replace: "let turned = atan2(-from_middle.x, -from_middle.y);", caughtBy: "transition-clock-early" },
  { name: "a slat too many", file: COVER, find: "const SLATS = 6.0;", replace: "const SLATS = 7.0;", caughtBy: "transition-blinds" },
  { name: "a transition measures the clip and not the canvas", file: COVER, find: "uncovered_by(cover.reveal, cover.revealed, cover.canvas, at)", replace: "uncovered_by(cover.reveal, cover.revealed, cover.seen.zw, at)", caughtBy: "transition-boxed-iris" },
  { name: "a cut without its blur", file: LAYING, find: "let mix = Mixing::of(laid.effects.blend, laid.part);\n        let finish", replace: "let mix = Mixing::of(laid.effects.blend, laid.part);\n        let sigma = 0.0 * sigma;\n        let finish", caughtBy: "transition-boxed-treated-blur" },
  { name: "bars that let the picture through", file: FINISH_SHADER, find: "return vec4f(0.0, 0.0, 0.0, 1.0);\n  }\n  var above", replace: "return vec4f(0.0, 0.0, 0.0, 0.5);\n  }\n  var above", caughtBy: "effect-letterbox" },
  { name: "bars of the canvas and not of the clip", file: FINISH, find: "seen.width() / across / ratio * down", replace: "1.2 * seen.width() / across / ratio * down", caughtBy: "effect-letterbox" },
  { name: "a vignette that is round", file: FINISH_SHADER, find: "let way = length((at - finish.dressed.xy - half_size) / half_size) / sqrt(2.0);", replace: "let way = length((at - finish.dressed.xy - half_size) / half_size.y) / sqrt(2.0);", caughtBy: "effect-vignette" },
  { name: "the grain of another seed", file: GRAIN, find: "upload(gpu, pattern as i64 + 1)", replace: "upload(gpu, pattern as i64 + 2)", caughtBy: "effect-grain-most" },
  { name: "grain as large in every size", file: GRAIN, find: "if across == 1.0 && down == 1.0 {", replace: "if across > 0.0 {", caughtBy: "effect-smaller-grain" },
  { name: "a mask that isn't inverted", file: FINISH, find: "mask_inverts: u32::from(mask.invert),", replace: "mask_inverts: 0,", caughtBy: "effect-mask-inverted" },
  { name: "a mask on the canvas and not in its clip", file: FINISH, find: "frame.x0 + mask.x * across + half_width,", replace: "mask.x * across + half_width,", caughtBy: "effect-mask-rectangle" },
  { name: "a mask without its feather", file: FINISH_SHADER, find: "outside / max(finish.mask_feather, 1.0)", replace: "outside", caughtBy: "effect-mask-soft" },
  { name: "a mask that stays where its first key is", file: TREATMENTS, find: "mask.at(keys, visual.local, area", replace: "mask.at(keys, 0.0, area", caughtBy: "effect-mask-keyed" },
  { name: "a key that keeps its spill", file: FINISH, find: "spill: key.spill as f32,", replace: "spill: 0.0,", caughtBy: "effect-chroma-key-spill" },
  { name: "a key with twice the softness", file: FINISH_SHADER, find: "- finish.key.z) / finish.key.w, 0.0, 1.0)", replace: "- finish.key.z) / finish.key.w * 0.5, 0.0, 1.0)", caughtBy: "effect-chroma-key" },
  { name: "screen instead of multiply", file: LAYING, find: "BlendMode::Multiply => Self::Blend(Blend::Multiply),", replace: "BlendMode::Multiply => Self::Blend(Blend::Screen),", caughtBy: "effect-blend-multiply" },
  { name: "overlay with its colours swapped", file: FINISH_SHADER, find: "2.0 * below * above, below <= vec3f(0.5))", replace: "2.0 * below * above, above <= vec3f(0.5))", caughtBy: "effect-blend-overlay" },
  { name: "lighten that darkens", file: FINISH_SHADER, find: "case 3u: { return max(below, above); }", replace: "case 3u: { return min(below, above); }", caughtBy: "effect-blend-lighten" },
  { name: "a faded blend at full strength", file: FINISH_SHADER, find: "mix(below, mixed, kept.a)", replace: "mix(below, mixed, colour.a)", caughtBy: "effect-blend-darken-faded" },
  { name: "tables read half a step beside", file: FINISH_SHADER, find: "(rgb * (side - 1.0) + 0.5) / side", replace: "(rgb * (side - 1.0) + 1.5) / side", caughtBy: "effect-look-" },
  { name: "red and blue of a table swapped", file: FINISH_SHADER, find: "/ side, 0.0).rgb;\n  }\n  if finish.levels", replace: "/ side, 0.0).bgr;\n  }\n  if finish.levels", caughtBy: "effect-lut-3d" },
  { name: "one level too many", file: FINISH_SHADER, find: "rgb = min(floor(rgb * finish.levels), vec3f(finish.levels - 1.0)) / (finish.levels - 1.0);", replace: "rgb = floor(rgb * finish.levels) / finish.levels;", caughtBy: "effect-posterize" },
  { name: "a picture that isn't turned over", file: FOOTAGE_SHADER, find: "values.shown.x - place, values.is_mirrored != 0u)", replace: "values.shown.x - place, values.is_mirrored == 2u)", caughtBy: "effect-mirror" },
  { name: "shaking at another moment", file: RECIPE, find: "shake.window_at(seconds, size, zoomed, scale)", replace: "shake.window_at(seconds + 0.1, size, zoomed, scale)", caughtBy: "effect-shake" },
  { name: "blocks twice as large", file: RECIPE, find: "block: whole_pixels(effects.pixelate).max(1.0),", replace: "block: (2.0 * whole_pixels(effects.pixelate)).max(1.0),", caughtBy: "effect-pixelate" },
  { name: "red and blue pulled apart the other way", file: PLATE_SHADER, find: "vec3f(picture_at(at - way).r, own.g, picture_at(at + way).b)", replace: "vec3f(picture_at(at + way).r, own.g, picture_at(at - way).b)", caughtBy: "effect-rgb-split" },
  { name: "sharpening with half the weight", file: PLATE_SHADER, find: "let sharp = own * (1.0 + 4.0 * values.sharpen) - around * values.sharpen;", replace: "let sharp = own * (1.0 + 2.0 * values.sharpen) - around * values.sharpen * 0.5;", caughtBy: "effect-sharpen" },
  { name: "a glow that is added and not screened", file: PLATE_SHADER, find: "return colour + light - colour * light;", replace: "return colour + light;", caughtBy: "effect-glow" },
  { name: "a glow half as wide", file: PLATE, find: "shop.softened(&sheet, glow.sigma / 2.0, FINEST_LIGHT)", replace: "shop.softened(&sheet, glow.sigma / 4.0, FINEST_LIGHT)", caughtBy: "effect-glow" },
  { name: "a blur in canvas pixels at any size", file: RECIPE, find: "blur: effects.blur.unwrap_or(0.0) * scale,", replace: "blur: effects.blur.unwrap_or(0.0),", caughtBy: "effect-smaller-blur" },
  { name: "a blur is left out beside a glow", file: PLATE, find: "if recipe.blur > 0.0 {", replace: "if recipe.blur > 0.0 && recipe.glow.is_none() {", caughtBy: "effect-stack-all" },
  { name: "a kept picture for another frame", file: LAYING, find: "std::ptr::eq(kept.frame.as_ptr(), Arc::as_ptr(clip.frame))", replace: "kept.frame.strong_count() < 9", caughtBy: "effect-blur" },
  { name: "one blur over a picture and its bars", file: LAYING, find: "let is_apart = is_mixed || layer.cut.blur > 0.0;", replace: "let is_apart = is_mixed;", caughtBy: "transition-boxed-treated-blur" },
  { name: "steps made after the zoom", file: LAYING, find: "let is_stepped_first = is_zoomed && recipe.levels.is_some();", replace: "let is_stepped_first = false;", caughtBy: "effect-zoomed-look" },
  { name: "blocks averaged across only", file: PLATE, find: "sides: (1.0, block),", replace: "sides: (1.0, 1.0),", caughtBy: "effect-pixelate" },
  { name: "a mix with a canvas whose draws still wait", file: WORKSHOP, find: "if reads_canvas || (is_on_canvas && draw.before != Before::Keep) {", replace: "if is_on_canvas && draw.before != Before::Keep {", caughtBy: "effect-blend-overlay" },
];
