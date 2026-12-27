// A clip's picture that later effects look around in: colours and alpha apart, at its own size.
struct Values {
  cover: Cover,
  finish: Finish,
  // The whole picture's size, in its own pixels, as everything below.
  size: vec2f,
  // What the first pixel of `first` stands for. Counted in blocks when there are any.
  corner: vec2f,
  // Where the pixel of the target at 0, 0 lies in the picture.
  shift: vec2f,
  // The first pixel of the glow, which is half as large.
  glow_corner: vec2f,
  // The side of the blocks that `first` holds a pixel for each of.
  block: f32,
  // How far red and blue are pulled apart to each side.
  split: f32,
  sharpen: f32,
  glow: f32,
  threshold: f32,
  // Whether the colours of `first` are premultiplied.
  is_joined: u32,
  // The pixels of `first` that `blocks` takes together, across and down.
  sides: vec2f,
}
@group(0) @binding(0) var<uniform> values: Values;

// How bright the light around the brightest parts gets, before it nears white.
const GLOW_GAIN = 2.2;

fn picture_at(at: vec2i) -> vec4f {
  let inside = clamp(at, vec2i(0), vec2i(values.size) - 1);
  return textureLoad(first, inside / i32(values.block) - vec2i(values.corner), 0);
}

fn split_at(at: vec2i) -> vec3f {
  let own = picture_at(at).rgb;
  if values.split == 0.0 {
    return own;
  }
  let way = vec2i(i32(values.split), 0);
  return vec3f(picture_at(at - way).r, own.g, picture_at(at + way).b);
}

// The neighbour before the first pixel is the second one, as in ffmpeg's convolution.
fn before(at: i32) -> i32 {
  return select(at - 1, 1, at == 0);
}

fn treated(at: vec2i) -> vec4f {
  let alpha = picture_at(at).a;
  let own = split_at(at);
  if values.sharpen == 0.0 {
    return vec4f(own, alpha);
  }
  let around = split_at(vec2i(before(at.x), at.y)) + split_at(at + vec2i(1, 0))
    + split_at(vec2i(at.x, before(at.y))) + split_at(at + vec2i(0, 1));
  let sharp = own * (1.0 + 4.0 * values.sharpen) - around * values.sharpen;
  return vec4f(clamp(sharp, vec3f(0.0), vec3f(1.0)), alpha);
}

fn glowing(colour: vec3f, at: vec2f) -> vec3f {
  let place = (at - values.glow_corner) / 2.0 / vec2f(textureDimensions(second));
  let bright = textureSampleLevel(second, smooth_sampler, place, 0.0).rgb;
  let light = 1.0 - exp(-GLOW_GAIN * values.glow * bright);
  return colour + light - colour * light;
}

@fragment
fn plate(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let canvas = position.xy + values.cover.origin;
  let share = coverage(values.cover, canvas);
  if share <= 0.0 && values.finish.output != 1u && values.finish.blend == 0u {
    return vec4f(0.0);
  }
  let at = position.xy + values.shift;
  var colour = treated(vec2i(floor(at)));
  if values.is_joined != 0u {
    colour = vec4f(colour.rgb / max(colour.a, 1e-5), colour.a);
  }
  if values.glow > 0.0 {
    colour = vec4f(glowing(colour.rgb, at), colour.a);
  }
  return finished(values.finish, colour, canvas, share);
}

@fragment
fn blocks(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let sides = vec2i(values.sides);
  let from_ = (vec2i(position.xy) + vec2i(values.shift)) * sides;
  let to_ = min(from_ + sides, vec2i(values.size));
  var sum = vec4f(0.0);
  for (var y = from_.y; y < to_.y; y++) {
    for (var x = from_.x; x < to_.x; x++) {
      sum += textureLoad(first, vec2i(x, y) - vec2i(values.corner), 0);
    }
  }
  let count = max(to_ - from_, vec2i(0));
  return graded(values.finish, sum / f32(max(count.x * count.y, 1)));
}

// What is brighter than the threshold, in half the size.
@fragment
fn bright(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = vec2i(position.xy) * 2 + vec2i(values.shift);
  var sum = vec3f(0.0);
  for (var i = 0; i < 4; i++) {
    let colour = picture_at(at + vec2i(i & 1, i >> 1u)).rgb;
    sum += clamp((colour - values.threshold) / (1.0 - values.threshold), vec3f(0.0), vec3f(1.0));
  }
  return vec4f(sum / 4.0, 1.0);
}

// Only what lies on the picture.
@fragment
fn overlaid(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let canvas = position.xy + values.cover.origin;
  return overlay(values.finish, canvas) * coverage(values.cover, canvas);
}
