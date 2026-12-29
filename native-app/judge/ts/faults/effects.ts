import type { PictureFault } from "./pictures.ts";

const COVER = "uncut-render/src/shaders/cover.wgsl";
const FINISH = "uncut-render/src/effects/finish.rs";
const FINISH_SHADER = "uncut-render/src/shaders/finish.wgsl";
const FOOTAGE_SHADER = "uncut-render/src/shaders/footage.wgsl";
const LAYING = "uncut-render/src/effects/mod.rs";
const RECIPE = "uncut-render/src/effects/recipe.rs";

/** Effects, transitions, masks and blend modes that are missing, wrong or the other way round. */
export const EFFECT_FAULTS: ReadonlyArray<PictureFault> = [
  {
    name: "a wipe from the wrong side",
    file: COVER,
    find: "case 1u: { return share * size.x - at.x; }",
    replace: "case 1u: { return at.x - (1.0 - share) * size.x; }",
    caughtBy: "transition-wipe-early",
  },
  {
    name: "a clock that turns the other way",
    file: COVER,
    find: "let turned = atan2(from_middle.x, up);",
    replace: "let turned = atan2(-from_middle.x, up);",
    caughtBy: "transition-clock-early",
  },
  {
    name: "bars that let the picture through",
    file: FINISH_SHADER,
    find: "return vec4f(0.0, 0.0, 0.0, 1.0);\n  }\n  if finish.vignette",
    replace: "return vec4f(0.0, 0.0, 0.0, 0.5);\n  }\n  if finish.vignette",
    caughtBy: "effect-letterbox",
  },
  {
    name: "a mask that isn't inverted",
    file: FINISH,
    find: "mask_inverts: u32::from(mask.invert),",
    replace: "mask_inverts: 0,",
    caughtBy: "effect-mask-inverted",
  },
  {
    name: "screen instead of multiply",
    file: LAYING,
    find: "BlendMode::Multiply => Self::Blend(Blend::Multiply),",
    replace: "BlendMode::Multiply => Self::Blend(Blend::Screen),",
    caughtBy: "effect-blend-multiply",
  },
  {
    name: "lighten that darkens",
    file: FINISH_SHADER,
    find: "case 3u: { return max(below, above); }",
    replace: "case 3u: { return min(below, above); }",
    caughtBy: "effect-blend-lighten",
  },
  {
    name: "red and blue of a table swapped",
    file: FINISH_SHADER,
    find: "/ side, 0.0).rgb;\n  }\n  if finish.levels",
    replace: "/ side, 0.0).bgr;\n  }\n  if finish.levels",
    caughtBy: "effect-lut-3d",
  },
  {
    name: "one level too many",
    file: FINISH_SHADER,
    find: "rgb = min(floor(rgb * finish.levels), vec3f(finish.levels - 1.0)) / (finish.levels - 1.0);",
    replace: "rgb = floor(rgb * finish.levels) / finish.levels;",
    caughtBy: "effect-posterize",
  },
  {
    name: "a picture that isn't turned over",
    file: FOOTAGE_SHADER,
    find: "values.shown.x - place, values.is_mirrored != 0u)",
    replace: "values.shown.x - place, values.is_mirrored == 2u)",
    caughtBy: "effect-mirror",
  },
  {
    name: "blocks twice as large",
    file: RECIPE,
    find: "block: whole_pixels(effects.pixelate).max(1.0),",
    replace: "block: (2.0 * whole_pixels(effects.pixelate)).max(1.0),",
    caughtBy: "effect-pixelate",
  },
];
