@group(0) @binding(1) var first: texture_2d<f32>;
@group(0) @binding(2) var second: texture_2d<f32>;
@group(0) @binding(3) var third: texture_2d<f32>;
@group(0) @binding(4) var colours: texture_3d<f32>;
@group(0) @binding(5) var smooth_sampler: sampler;

@vertex
fn everywhere(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
  let at = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
  return vec4f(at * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
}

// The bicubic curve of ffmpeg's scaler: B = 0, C = 0.6.
fn bicubic(distance: f32) -> f32 {
  let d = abs(distance);
  if d < 1.0 {
    return (1.4 * d - 2.4) * d * d + 1.0;
  }
  if d < 2.0 {
    return ((-0.6 * d + 3.0) * d - 4.8) * d + 2.4;
  }
  return 0.0;
}
