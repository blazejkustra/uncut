struct Values {
  cover: Cover,
  colour: vec4f,
  // The canvas pixel of the picture's first pixel.
  corner: vec2f,
  // What the picture counts, 1 unless several are averaged.
  weight: f32,
}
@group(0) @binding(0) var<uniform> values: Values;

@fragment
fn lay(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = position.xy + values.cover.origin;
  let colour = textureLoad(first, vec2i(floor(at - values.corner)), 0);
  return colour * coverage(values.cover, at) * values.weight;
}

@fragment
fn solid(@builtin(position) position: vec4f) -> @location(0) vec4f {
  return values.colour * coverage(values.cover, position.xy + values.cover.origin);
}
