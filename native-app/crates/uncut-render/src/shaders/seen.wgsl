struct Values {
  faces: array<vec4f, 32>,
  count: u32,
  is_round: u32,
  feather: f32,
  has_matte: u32,
  cut: f32,
  softness: f32,
  reach: f32,
  rest: f32,
}
@group(0) @binding(0) var<uniform> values: Values;

// How much of a pixel a face covers. The soft edge lies outside, so that nothing of it shows.
fn on_face(at: vec2f, face: vec4f) -> f32 {
  let half = max(face.zw * 0.5, vec2f(0.5));
  let from_middle = at - face.xy - half;
  var outside: f32;
  if values.is_round != 0u {
    outside = (length(from_middle / half) - 1.0) * min(half.x, half.y);
  } else {
    outside = length(max(abs(from_middle) - half, vec2f(0.0)));
  }
  return clamp(1.0 - outside / values.feather, 0.0, 1.0);
}

fn with_faces_blurred(pixel: vec2i, at: vec2f) -> vec4f {
  let own = textureLoad(first, pixel, 0);
  var covered = 0.0;
  for (var i = 0u; i < values.count; i++) {
    covered = max(covered, on_face(at, values.faces[i]));
  }
  if covered <= 0.0 {
    return own;
  }
  return mix(own, textureLoad(second, pixel, 0), covered);
}

fn kept(at: vec2f, size: vec2f) -> f32 {
  let level = textureSampleLevel(third, smooth_sampler, at / size, 0.0).r;
  return clamp((level - values.cut) / values.softness + 0.5, 0.0, 1.0);
}

// Pixels, at the size of 1080p, in which the old background still shows inside the edge.
const RIM = 4.0;

// The edge takes the colour from further inside, where nothing of the background is in it.
fn without_background(own: vec4f, at: vec2f, size: vec2f) -> vec4f {
  let share = kept(at, size);
  if share <= 0.0 {
    return vec4f(0.0);
  }
  let rim = RIM * values.reach;
  var least = share;
  var inwards = vec2f(0.0);
  for (var way = 0; way < 8; way++) {
    let turn = f32(way) * 0.7853982;
    let there = vec2f(cos(turn), sin(turn));
    let level = kept(at + there * rim, size);
    least = min(least, level);
    inwards += there * level;
  }
  if least >= 0.98 || length(inwards) < 0.1 {
    return own * share;
  }
  inwards = normalize(inwards);
  var inside = at;
  for (var stride = 0; stride < 6 && kept(inside, size) < 0.98; stride++) {
    inside += inwards * values.reach * 2.0;
  }
  inside += inwards * rim;
  if kept(inside, size) < 0.9 {
    return own * share;
  }
  let inner = textureLoad(first, vec2i(clamp(inside, vec2f(0.0), size - 1.0)), 0);
  return mix(own, inner, 1.0 - least) * share;
}

@fragment
fn seen(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let size = vec2f(textureDimensions(first));
  let colour = with_faces_blurred(vec2i(position.xy), position.xy);
  if values.has_matte == 0u {
    return colour;
  }
  return without_background(colour, position.xy, size);
}
