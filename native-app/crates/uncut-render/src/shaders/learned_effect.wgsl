
struct UncutValues {
  place: vec4f,
  size: vec2f,
  seconds: f32,
  UNCUT_PARAMS
}
@group(0) @binding(0) var<uniform> uncut_values: UncutValues;
@group(0) @binding(1) var uncut_picture: texture_2d<f32>;
@group(0) @binding(5) var uncut_sampler: sampler;

fn frame(uv: vec2f) -> vec4f {
  let colour = textureSampleLevel(uncut_picture, uncut_sampler, uv, 0.0);
  return vec4f(colour.rgb / max(colour.a, 1e-5), colour.a);
}

@vertex
fn everywhere(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
  let at = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
  return vec4f(at * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn uncut_colour(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let uv = position.xy * uncut_values.place.xy + uncut_values.place.zw;
  if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
    return vec4f(0.0);
  }
  let alpha = frame(uv).a;
  let colour = effect(uv, uncut_values.seconds, uncut_values.size UNCUT_ARGUMENT);
  return vec4f(clamp(colour.rgb, vec3f(0.0), vec3f(1.0)) * alpha, alpha);
}
