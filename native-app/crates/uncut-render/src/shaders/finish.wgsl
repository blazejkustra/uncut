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
  // Whether `third` holds the lattice of the grain. Else it holds the grain itself.
  has_lattice: u32,
  // Where the upper bar ends and the lower one begins.
  bars: vec2f,
  // The canvas pixel of the first pixel of the copy of what lies beneath.
  below: vec2f,
  // Mixes with that copy: 1 overlay, 2 add, 3 lighten, 4 darken.
  blend: u32,
  // 0 lays it on the canvas, 1 keeps colours and alpha apart for the next step, 2 joins them.
  output: u32,
}

const LUMA = vec3f(0.2126, 0.7152, 0.0722);
const GRAIN_FREQUENCY = 0.65;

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

// The noise of SVG's feTurbulence. `third` holds a gradient for the grey and one for the alpha at each
// point of its lattice, which repeats.
fn lattice(cell: vec2i, way: vec2f) -> vec2f {
  let gradients = textureLoad(third, cell & vec2i(255), 0);
  return vec2f(dot(gradients.xy, way), dot(gradients.zw, way));
}

fn noise(at: vec2f) -> vec2f {
  let cell = vec2i(floor(at));
  let f = fract(at);
  let ease = f * f * (3.0 - 2.0 * f);
  let upper = mix(lattice(cell, f), lattice(cell + vec2i(1, 0), f - vec2f(1.0, 0.0)), ease.x);
  let lower = mix(lattice(cell + vec2i(0, 1), f - vec2f(0.0, 1.0)), lattice(cell + vec2i(1, 1), f - 1.0), ease.x);
  return mix(upper, lower, ease.y);
}

// Its first pixel is one step into the lattice, as in the browser.
fn grain_from_lattice(pixel: vec2f) -> vec4f {
  let place = (pixel + 0.5) * GRAIN_FREQUENCY;
  let sum = noise(place) + noise(place * 2.0) / 2.0;
  let grey_and_alpha = clamp(sum * 0.5 + 0.5, vec2f(0.0), vec2f(1.0));
  let light = grey_and_alpha.x;
  let grey = select(1.055 * pow(light, 1.0 / 2.4) - 0.055, light * 12.92, light <= 0.0031308);
  return vec4f(vec3f(grey), 1.0) * grey_and_alpha.y;
}

fn grain_over(finish: Finish, at: vec2f) -> vec4f {
  let pixel = at - finish.dressed.xy;
  if finish.has_lattice != 0u {
    return grain_from_lattice(pixel) * finish.grain;
  }
  return textureLoad(third, vec2i(floor(pixel)), 0) * finish.grain;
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

// Bars over a vignette over grain.
fn overlay(finish: Finish, at: vec2f) -> vec4f {
  if at.y < finish.bars.x || at.y > finish.bars.y {
    return vec4f(0.0, 0.0, 0.0, 1.0);
  }
  var above = vec4f(0.0);
  if finish.grain > 0.0 {
    above = grain_over(finish, at);
  }
  if finish.vignette.y > 0.0 {
    let dark = vignette_at(finish, at);
    above = vec4f(above.rgb * (1.0 - dark), above.a + dark - above.a * dark);
  }
  return above;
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
fn finished(finish: Finish, colour: vec4f, at: vec2f, share: f32) -> vec4f {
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
