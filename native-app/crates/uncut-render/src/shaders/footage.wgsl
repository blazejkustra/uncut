struct Values {
  cover: Cover,
  // From Y, Cb and Cr to R, G and B.
  rows: array<vec4f, 3>,
  // What the planes hold for black, and twice for no colour.
  zero: vec4f,
  // The whole picture as it is shown, left, top, width and height, in pixels of the canvas texture.
  content: vec4f,
  // The picture's pixels as shown, turned, and its colour samples.
  shown: vec2f,
  samples: vec2f,
  // Where the first colour sample lies as shown, in pixels of the picture. The next is 2 further.
  sited: vec2f,
  // The canvas column of the first pixel between the two passes.
  column: f32,
  // The shown rows of the first pixel between the two passes, of the picture and of its colours.
  row: f32,
  colour_row: f32,
  // 1, 2 or 3.
  planes: u32,
  // Quarter turns clockwise.
  turns: u32,
  has_alpha: u32,
  is_premultiplied: u32,
  // 0 keeps the colours, 1 reads them as SMPTE-C, 2 looks them up.
  tone: u32,
  // Shows it turned over, left to right.
  is_mirrored: u32,
  rest: u32,
  finish: Finish,
}
@group(0) @binding(0) var<uniform> values: Values;

fn stored(shown: vec2i, size: vec2f) -> vec2i {
  let last = vec2i(size) - 1;
  let inside = clamp(shown, vec2i(0), last);
  switch values.turns {
    case 1u: { return vec2i(inside.y, last.x - inside.x); }
    case 2u: { return last - inside; }
    case 3u: { return vec2i(last.y - inside.y, inside.x); }
    default: { return inside; }
  }
}

fn picture_at(shown: vec2i) -> vec4f {
  let one = textureLoad(first, stored(shown, values.shown), 0);
  let alpha = select(1.0, one.a, values.has_alpha != 0u);
  let share = select(alpha, 1.0, values.is_premultiplied != 0u);
  return vec4f(one.rgb * share, alpha);
}

fn brightness_at(shown: vec2i) -> f32 {
  return textureLoad(first, stored(shown, values.shown), 0).r - values.zero.x;
}

fn colours_at(shown: vec2i) -> vec2f {
  let at = stored(shown, values.samples);
  let both = textureLoad(second, at, 0).rg;
  if values.planes == 3u {
    return vec2f(both.r, textureLoad(third, at, 0).r) - values.zero.yz;
  }
  return both - values.zero.yz;
}

struct Reach {
  center: f32,
  wide: f32,
  from_: i32,
  to_: i32,
}

// The samples that make up one pixel along an axis, `at` in pixels of the picture and `ratio` of
// them to a pixel. Shrinking takes in more of them.
fn reach(at: f32, ratio: f32, first_sample: f32, spacing: f32) -> Reach {
  let center = (at - first_sample) / spacing;
  let wide = max(ratio / spacing, 1.0);
  return Reach(center, wide, i32(ceil(center - 2.0 * wide)), i32(floor(center + 2.0 * wide)));
}

fn weight_of(r: Reach, index: i32) -> f32 {
  return bicubic((f32(index) - r.center) / r.wide);
}

fn picture_across(r: Reach, row: i32) -> vec4f {
  var sum = vec4f(0.0);
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = weight_of(r, i);
    sum += weight * picture_at(vec2i(i, row));
    total += weight;
  }
  return sum / total;
}

fn brightness_across(r: Reach, row: i32) -> f32 {
  var sum = 0.0;
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = weight_of(r, i);
    sum += weight * brightness_at(vec2i(i, row));
    total += weight;
  }
  return sum / total;
}

fn colours_across(r: Reach, row: i32) -> vec2f {
  var sum = vec2f(0.0);
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = weight_of(r, i);
    sum += weight * colours_at(vec2i(i, row));
    total += weight;
  }
  return sum / total;
}

// A row of the result holds a row of the brightness, and beside it one of the colours, which have
// half as many: the two don't belong together before the second pass.
@fragment
fn across(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let ratio = values.shown.x / values.content.z;
  let place = (position.x + values.column - values.content.x) * ratio;
  let at = select(place, values.shown.x - place, values.is_mirrored != 0u);
  let down = i32(floor(position.y));
  let row = down + i32(values.row);
  let whole = reach(at, ratio, 0.5, 1.0);
  if values.planes == 1u {
    return picture_across(whole, row);
  }
  var colours = vec2f(0.0);
  let colour_row = down + i32(values.colour_row);
  if colour_row < i32(values.samples.y) {
    colours = colours_across(reach(at, ratio, values.sited.x, 2.0), colour_row);
  }
  return vec4f(brightness_across(whole, row), colours, 1.0);
}

fn to_light(encoded: vec3f) -> vec3f {
  return select(pow((encoded + 0.099) / 1.099, vec3f(1.0 / 0.45)), encoded / 4.5, encoded < vec3f(0.081));
}

fn from_light(light: vec3f) -> vec3f {
  return select(1.099 * pow(max(light, vec3f(0.0)), vec3f(0.45)) - 0.099, light * 4.5, light < vec3f(0.018));
}

// Sharp edges reach beyond black and white. That stays, as it does in the frames of a video: it shows
// where the picture is laid half transparent over another.
fn toned(colour: vec3f) -> vec3f {
  let inside = clamp(colour, vec3f(0.0), vec3f(1.0));
  switch values.tone {
    case 1u: {
      let light = to_light(inside);
      let hd = vec3f(
        dot(vec3f(0.939542, 0.050181, 0.010277), light),
        dot(vec3f(0.017772, 0.965793, 0.016435), light),
        dot(vec3f(-0.001622, -0.004370, 1.005992), light));
      return clamp(from_light(hd), vec3f(0.0), vec3f(1.0));
    }
    case 2u: {
      let side = f32(textureDimensions(colours).x);
      return textureSampleLevel(colours, smooth_sampler, (inside * (side - 1.0) + 0.5) / side, 0.0).rgb;
    }
    default: { return colour; }
  }
}

fn between(column: i32, row: i32, rows: f32, first_row: f32) -> vec4f {
  return textureLoad(first, vec2i(column, clamp(row, 0, i32(rows) - 1) - i32(first_row)), 0);
}

fn picture_down(r: Reach, column: i32) -> vec4f {
  var sum = vec4f(0.0);
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = weight_of(r, i);
    sum += weight * between(column, i, values.shown.y, values.row);
    total += weight;
  }
  return sum / total;
}

fn colours_down(r: Reach, column: i32) -> vec2f {
  var sum = vec2f(0.0);
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = weight_of(r, i);
    sum += weight * between(column, i, values.samples.y, values.colour_row).gb;
    total += weight;
  }
  return sum / total;
}

fn to_rgb(sample: vec3f) -> vec3f {
  return vec3f(dot(values.rows[0].xyz, sample), dot(values.rows[1].xyz, sample), dot(values.rows[2].xyz, sample));
}

// The picture's colour, encoded RGB with a straight alpha.
fn colour_at(canvas: vec2f) -> vec4f {
  let column = i32(floor(canvas.x - values.column));
  let ratio = values.shown.y / values.content.w;
  let at = (canvas.y - values.content.y) * ratio;
  let sum = picture_down(reach(at, ratio, 0.5, 1.0), column);
  if values.planes != 1u {
    let colours = colours_down(reach(at, ratio, values.sited.y, 2.0), column);
    return vec4f(toned(to_rgb(vec3f(sum.r, colours))), 1.0);
  }
  if values.has_alpha == 0u {
    return vec4f(toned(sum.rgb), 1.0);
  }
  let alpha = clamp(sum.a, 0.0, 1.0);
  if alpha <= 0.0 {
    return vec4f(0.0);
  }
  return vec4f(toned(sum.rgb / alpha), alpha);
}

@fragment
fn onto(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let canvas = position.xy + values.cover.origin;
  let share = coverage(values.cover, canvas);
  if share <= 0.0 {
    return vec4f(0.0);
  }
  let colour = colour_at(canvas);
  return vec4f(colour.rgb * colour.a, colour.a) * share;
}

// The same with everything of `Finish`.
@fragment
fn onto_finished(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let canvas = position.xy + values.cover.origin;
  let share = coverage(values.cover, canvas);
  if share <= 0.0 && values.finish.blend == 0u {
    return vec4f(0.0);
  }
  return finished(values.finish, recoloured(values.finish, colour_at(canvas)), canvas, share);
}
