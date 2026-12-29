struct Values {
  // From the pixels of the target to those of the flat picture, times a divisor: what x, y and 1 add.
  x: vec4f,
  y: vec4f,
  start: vec4f,
}
@group(0) @binding(0) var<uniform> values: Values;

const LOOKS = 4;

fn flat_at(at: vec2f) -> vec3f {
  return at.x * values.x.xyz + at.y * values.y.xyz + values.start.xyz;
}

@fragment
fn tilted(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let size = vec2f(textureDimensions(first));
  var sum = vec4f(0.0);
  for (var row = 0; row < LOOKS; row++) {
    for (var column = 0; column < LOOKS; column++) {
      let within = (vec2f(f32(column), f32(row)) + 0.5) / f32(LOOKS) - 0.5;
      let place = flat_at(position.xy + within);
      let at = place.xy / place.z;
      if place.z > 0.0 && all(at > vec2f(-0.5)) && all(at < size + 0.5) {
        sum += textureSampleLevel(first, smooth_sampler, at / size, 0.0);
      }
    }
  }
  return sum / f32(LOOKS * LOOKS);
}
