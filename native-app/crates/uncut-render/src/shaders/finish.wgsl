@group(0) @binding(6) var grades: texture_3d<f32>;

// What happens to a clip's picture after its scale, and what lies on it.
struct Finish {
  // What a chroma key takes out: its Cb and Cr, its tolerance and its softness.
  key: vec4f,
  // The middle of the mask and half its size, in pixels of the canvas texture.
  mask: vec4f,
  // The edges of the part that vignette, grain and bars lie on, in the same pixels.
  dressed: vec4f,
  spill: f32,
  // The channel of the key's own colour, 3 for a key that has none to spill.
  spill_channel: u32,
  // Of a posterize, 0 for none.
  levels: f32,
  // 1 keys the picture, 2 looks its colours up in `grades`, 4 keeps them between black and white.
  steps: u32,
  // 0 for none, 1 for a rectangle, 2 for an ellipse.
  mask_shape: u32,
  mask_inverts: u32,
  mask_radius: f32,
  mask_feather: f32,
  // Where a vignette begins, as a share of the way to the corners, and how dark it is there.
  vignette: vec2f,
  grain: f32,
  grain_seed: u32,
  // Where the upper bar ends and the lower one begins.
  bars: vec2f,
  // The canvas pixel of the first pixel of the copy of what lies beneath.
  below: vec2f,
  // Mixes with that copy: 1 overlay, 2 add, 3 lighten, 4 darken.
  blend: u32,
  // 0 lays it on the canvas, 1 keeps colours and alpha apart for the next step, 2 joins them.
  output: u32,
  // How many pixels one of a canvas with a shorter side of 1080 is.
  grain_unit: f32,
}

const LUMA = vec3f(0.2126, 0.7152, 0.0722);
// The clumps of film grain on a canvas whose shorter side has 1080 pixels.
const FINE_CLUMP = 1.5;
const COARSE_CLUMP = 3.0;
// Along each side of a pixel that is larger than one of that canvas.
const MOST_GRAIN_SAMPLES = 4.0;

// `scaled` is the same colour, which beside an edge may be greener than green.
fn keyed(finish: Finish, colour: vec4f, scaled: vec3f) -> vec4f {
  let luma = dot(scaled, LUMA);
  let chroma = (scaled.br - luma) / (2.0 * (1.0 - LUMA.br));
  let kept = clamp((distance(chroma, finish.key.xy) - finish.key.z) / finish.key.w, 0.0, 1.0);
  var rgb = colour.rgb;
  if finish.spill_channel < 3u {
    let own = rgb[finish.spill_channel];
    let others = (rgb.r + rgb.g + rgb.b - own) / 2.0;
    rgb[finish.spill_channel] = max(own - finish.spill * max(own - others, 0.0), 0.0);
  }
  return vec4f(rgb, colour.a * kept);
}

fn graded(finish: Finish, colour: vec4f) -> vec4f {
  var rgb = colour.rgb;
  if (finish.steps & 2u) != 0u {
    let side = f32(textureDimensions(grades).x);
    rgb = textureSampleLevel(grades, smooth_sampler, (rgb * (side - 1.0) + 0.5) / side, 0.0).rgb;
  }
  if finish.levels > 0.0 {
    rgb = min(floor(rgb * finish.levels), vec3f(finish.levels - 1.0)) / (finish.levels - 1.0);
  }
  return vec4f(rgb, colour.a);
}

// `colour` has a straight alpha, before and after.
fn recoloured(finish: Finish, colour: vec4f) -> vec4f {
  if finish.steps == 0u {
    return colour;
  }
  var changed = clamp(colour, vec4f(0.0), vec4f(1.0));
  if (finish.steps & 1u) != 0u {
    changed = keyed(finish, changed, colour.rgb);
  }
  return graded(finish, changed);
}

fn masked(finish: Finish, at: vec2f) -> f32 {
  if finish.mask_shape == 0u {
    return 1.0;
  }
  let half_size = finish.mask.zw;
  let from_middle = at - finish.mask.xy;
  var outside = 0.0;
  if finish.mask_shape == 1u {
    let r = min(finish.mask_radius, min(half_size.x, half_size.y));
    let q = abs(from_middle) - half_size + r;
    outside = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
  } else {
    let near = length(from_middle / half_size);
    let steep = length(from_middle / half_size / half_size);
    outside = select(-min(half_size.x, half_size.y), near * (near - 1.0) / max(steep, 1e-9), steep > 0.0);
  }
  let share = clamp(0.5 - outside / max(finish.mask_feather, 1.0), 0.0, 1.0);
  return select(share, 1.0 - share, finish.mask_inverts != 0u);
}

fn random_at(cell: vec2i, seed: u32) -> f32 {
  var state = bitcast<vec3u>(vec3i(cell, 0)) + vec3u(0u, 0u, seed);
  state = state * 1664525u + 1013904223u;
  state.x += state.y * state.z;
  state.y += state.z * state.x;
  state.z += state.x * state.y;
  state ^= state >> vec3u(16u);
  state.x += state.y * state.z;
  return f32(state.x >> 8u) / 8388607.5 - 1.0;
}

// Smooth noise around 0 with a deviation of 1, in clumps this many pixels large.
fn clumps(at: vec2f, side: f32, seed: u32) -> f32 {
  let turned = vec2f(0.8 * at.x - 0.6 * at.y, 0.6 * at.x + 0.8 * at.y) / side;
  let cell = vec2i(floor(turned));
  let f = fract(turned);
  let ease = f * f * (3.0 - 2.0 * f);
  let upper = mix(random_at(cell, seed), random_at(cell + vec2i(1, 0), seed), ease.x);
  let lower = mix(random_at(cell + vec2i(0, 1), seed), random_at(cell + vec2i(1, 1), seed), ease.x);
  return mix(upper, lower, ease.y) / 0.43;
}

// The mean over a pixel, so that a small viewer shows the grain of the export as it looks from afar.
fn grain_at(finish: Finish, place: vec2f, share: f32) -> f32 {
  let count = clamp(ceil(1.0 / finish.grain_unit), 1.0, MOST_GRAIN_SAMPLES);
  var sum = 0.0;
  for (var y = 0.5; y < count; y += 1.0) {
    for (var x = 0.5; x < count; x += 1.0) {
      let at = place + vec2f(x, y) / count - 0.5;
      let fine = clumps(at, FINE_CLUMP * finish.grain_unit, finish.grain_seed);
      let coarse = clumps(at, COARSE_CLUMP * finish.grain_unit, finish.grain_seed ^ 0x5bd1e995u);
      sum += coarse * share + fine * (1.0 - share);
    }
  }
  return sum / (count * count) / length(vec2f(share, 1.0 - share));
}

// Film grain makes a colour a bit lighter or darker: not at all in black, most in the middle, little and
// in smaller clumps in the lights.
fn grained(finish: Finish, colour: vec3f, at: vec2f) -> vec3f {
  if finish.grain <= 0.0 {
    return colour;
  }
  let light = clamp(dot(colour, LUMA), 0.0, 1.0);
  let noise = grain_at(finish, at - finish.dressed.xy, mix(0.75, 0.25, light));
  let strength = 1.7 * (1.0 - exp(-3.0 * light)) * (1.0 - 0.85 * light);
  let change = noise * strength * finish.grain / max(light, 1e-3);
  return clamp(colour * max(1.0 + change, 0.0), vec3f(0.0), vec3f(1.0));
}

// A smooth step in 8 straight pieces, as the gradient of the TypeScript app has it.
fn vignette_at(finish: Finish, at: vec2f) -> f32 {
  let half_size = (finish.dressed.zw - finish.dressed.xy) / 2.0;
  let way = length((at - finish.dressed.xy - half_size) / half_size) / sqrt(2.0);
  let inner = finish.vignette.x;
  let step = clamp((way - inner) / (1.0 - inner), 0.0, 1.0) * 8.0;
  let ends = (vec2f(floor(step), ceil(step))) / 8.0;
  let levels = ends * ends * (3.0 - 2.0 * ends);
  return finish.vignette.y * mix(levels.x, levels.y, fract(step));
}

// Bars over a vignette.
fn overlay(finish: Finish, at: vec2f) -> vec4f {
  if at.y < finish.bars.x || at.y > finish.bars.y {
    return vec4f(0.0, 0.0, 0.0, 1.0);
  }
  if finish.vignette.y > 0.0 {
    return vec4f(0.0, 0.0, 0.0, vignette_at(finish, at));
  }
  return vec4f(0.0);
}

fn mixed_with(mode: u32, below: vec3f, above: vec3f) -> vec3f {
  switch mode {
    case 1u: {
      return select(1.0 - 2.0 * (1.0 - below) * (1.0 - above), 2.0 * below * above, below <= vec3f(0.5));
    }
    case 2u: { return min(below + above, vec3f(1.0)); }
    case 3u: { return max(below, above); }
    default: { return min(below, above); }
  }
}

// The last step of a picture: what is written for a colour with a straight alpha at a point of the
// canvas texture, of which `share` shows.
fn finished(finish: Finish, plain: vec4f, at: vec2f, share: f32) -> vec4f {
  let colour = vec4f(grained(finish, plain.rgb, at), plain.a);
  let joined = vec4f(colour.rgb * colour.a, colour.a);
  if finish.output != 0u {
    return select(joined * share, colour, finish.output == 1u);
  }
  let kept = joined * share * masked(finish, at);
  if finish.blend != 0u {
    let below = textureLoad(third, vec2i(floor(at - finish.below)), 0).rgb;
    let mixed = mixed_with(finish.blend, clamp(below, vec3f(0.0), vec3f(1.0)), clamp(colour.rgb, vec3f(0.0), vec3f(1.0)));
    return vec4f(mix(below, mixed, kept.a), 1.0);
  }
  let above = overlay(finish, at) * share;
  return above + kept * (1.0 - above.a);
}
