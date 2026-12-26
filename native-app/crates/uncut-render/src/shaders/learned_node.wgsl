struct UncutValues {
  to_box: vec4f,
  shift: vec2f,
  size: vec2f,
  seconds: f32,
  params: array<vec4f, 4>,
}
@group(0) @binding(0) var<uniform> uncut_values: UncutValues;

fn param(index: i32) -> f32 {
  let at = clamp(index, 0, 15);
  return uncut_values.params[at / 4][at % 4];
}

@vertex
fn everywhere(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
  let at = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
  return vec4f(at * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn uncut_colour(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let place = uncut_values.to_box;
  let at = position.x * place.xy + position.y * place.zw + uncut_values.shift;
  let colour = effect(at / uncut_values.size, uncut_values.seconds, uncut_values.size);
  let whole = clamp(colour, vec4f(0.0), vec4f(1.0));
  return vec4f(whole.rgb * whole.a, whole.a);
}
