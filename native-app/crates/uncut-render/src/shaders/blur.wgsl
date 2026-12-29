struct Values {
  // The way of a blur, in texels.
  way: vec2f,
  sigma: f32,
  // How many texels of the smaller picture one of the larger is.
  ratio: f32,
}
@group(0) @binding(0) var<uniform> values: Values;

fn texel(at: vec2f) -> vec4f {
  return textureSampleLevel(first, smooth_sampler, at / vec2f(textureDimensions(first)), 0.0);
}

@fragment
fn halve(@builtin(position) position: vec4f) -> @location(0) vec4f {
  return texel(position.xy * 2.0);
}

@fragment
fn blur(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let fall = -0.5 / (values.sigma * values.sigma);
  var sum = texel(position.xy);
  var total = 1.0;
  // One look between two texels weighs both.
  for (var i = 1; i <= i32(ceil(values.sigma * 3.0)); i += 2) {
    let near = exp(fall * f32(i * i));
    let far = exp(fall * f32((i + 1) * (i + 1)));
    let weight = near + far;
    let step = values.way * (f32(i) + far / weight);
    sum += (texel(position.xy + step) + texel(position.xy - step)) * weight;
    total += 2.0 * weight;
  }
  return sum / total;
}

// A cubic B-spline from four looks between texels, without the edges that bilinear growing shows.
@fragment
fn grow(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = position.xy * values.ratio - 0.5;
  let base = floor(at);
  let f = at - base;
  let f2 = f * f;
  let f3 = f2 * f;
  let w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
  let w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
  let w3 = f3 / 6.0;
  let w2 = 1.0 - w0 - w1 - w3;
  let near = w0 + w1;
  let far = w2 + w3;
  let a = base - 0.5 + w1 / near;
  let b = base + 1.5 + w3 / far;
  let top = texel(a) * near.x + texel(vec2f(b.x, a.y)) * far.x;
  let bottom = texel(vec2f(a.x, b.y)) * near.x + texel(b) * far.x;
  return top * near.y + bottom * far.y;
}
