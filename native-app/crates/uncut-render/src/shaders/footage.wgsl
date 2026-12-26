struct Values {
  cover: Cover,
  // From the planes to R, G and B.
  rows: array<vec4f, 3>,
  // The whole picture as it is shown, left, top, width and height, in pixels of the canvas texture.
  content: vec4f,
  // The picture's pixels as shown, turned.
  shown: vec2f,
  // The canvas column and the shown row of the first pixel between the two passes.
  corner: vec2f,
  // 1, 2 or 3.
  planes: u32,
  // Quarter turns clockwise.
  turns: u32,
  has_alpha: u32,
  is_premultiplied: u32,
  // 0 keeps the colours, 1 reads them as SMPTE-C, 2 looks them up.
  tone: u32,
}
@group(0) @binding(0) var<uniform> values: Values;

fn stored(shown: vec2i) -> vec2i {
  let last = vec2i(values.shown) - 1;
  switch values.turns {
    case 1u: { return vec2i(shown.y, last.x - shown.x); }
    case 2u: { return last - shown; }
    case 3u: { return vec2i(last.y - shown.y, shown.x); }
    default: { return shown; }
  }
}

fn pixel(shown: vec2i) -> vec4f {
  let at = stored(clamp(shown, vec2i(0), vec2i(values.shown) - 1));
  let one = textureLoad(first, at, 0);
  if values.planes == 1u {
    let alpha = select(1.0, one.a, values.has_alpha != 0u);
    let share = select(alpha, 1.0, values.is_premultiplied != 0u);
    return vec4f(one.rgb * share, alpha);
  }
  // Colour samples lie on every second column, and between two rows.
  let half_size = vec2f(textureDimensions(second));
  let between = (vec2f(at) * 0.5 + vec2f(0.5, 0.25)) / half_size;
  var chroma = textureSampleLevel(second, smooth_sampler, between, 0.0).rg;
  if values.planes == 3u {
    chroma.y = textureSampleLevel(third, smooth_sampler, between, 0.0).r;
  }
  let sample = vec4f(one.r, chroma, 1.0);
  return vec4f(dot(values.rows[0], sample), dot(values.rows[1], sample), dot(values.rows[2], sample), 1.0);
}

struct Reach {
  center: f32,
  wide: f32,
  from_: i32,
  to_: i32,
}

// The source pixels that make up one pixel along an axis. Shrinking takes in more of them.
fn reach(at: f32, start: f32, length: f32, count: f32) -> Reach {
  let ratio = count / length;
  let center = (at - start) * ratio - 0.5;
  let wide = max(ratio, 1.0);
  return Reach(center, wide, i32(ceil(center - 2.0 * wide)), i32(floor(center + 2.0 * wide)));
}

@fragment
fn across(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let row = i32(floor(position.y) + values.corner.y);
  let r = reach(position.x + values.corner.x, values.content.x, values.content.z, values.shown.x);
  var sum = vec4f(0.0);
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = bicubic((f32(i) - r.center) / r.wide);
    if weight != 0.0 {
      sum += weight * pixel(vec2i(i, row));
      total += weight;
    }
  }
  return sum / total;
}

fn to_light(encoded: vec3f) -> vec3f {
  return select(pow((encoded + 0.099) / 1.099, vec3f(1.0 / 0.45)), encoded / 4.5, encoded < vec3f(0.081));
}

fn from_light(light: vec3f) -> vec3f {
  return select(1.099 * pow(max(light, vec3f(0.0)), vec3f(0.45)) - 0.099, light * 4.5, light < vec3f(0.018));
}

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
    default: { return inside; }
  }
}

@fragment
fn onto(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = position.xy + values.cover.origin;
  let share = coverage(values.cover, at);
  if share <= 0.0 {
    return vec4f(0.0);
  }
  let column = i32(floor(at.x - values.corner.x));
  let r = reach(at.y, values.content.y, values.content.w, values.shown.y);
  let last = i32(values.shown.y) - 1;
  var sum = vec4f(0.0);
  var total = 0.0;
  for (var i = r.from_; i <= r.to_; i++) {
    let weight = bicubic((f32(i) - r.center) / r.wide);
    if weight != 0.0 {
      sum += weight * textureLoad(first, vec2i(column, clamp(i, 0, last) - i32(values.corner.y)), 0);
      total += weight;
    }
  }
  sum /= total;
  let alpha = clamp(sum.a, 0.0, 1.0);
  if values.has_alpha == 0u {
    return vec4f(toned(sum.rgb), 1.0) * share;
  }
  if alpha <= 0.0 {
    return vec4f(0.0);
  }
  return vec4f(toned(sum.rgb / alpha) * alpha, alpha) * share;
}
