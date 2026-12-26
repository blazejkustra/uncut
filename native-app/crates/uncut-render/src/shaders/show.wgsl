struct Values {
  // From R, G and B to what the encoder's planes hold.
  rows: array<vec4f, 3>,
  // The target pixel of the canvas's corner.
  corner: vec2f,
  // The distance between two numbers an encoder can tell apart, 0 for whatever the target rounds to.
  step: f32,
  is_straight: u32,
  // The first of the rows that a chroma plane holds.
  row: u32,
}
@group(0) @binding(0) var<uniform> values: Values;

fn canvas(at: vec2i) -> vec4f {
  let inside = clamp(at, vec2i(0), vec2i(textureDimensions(first)) - 1);
  return clamp(textureLoad(first, inside, 0), vec4f(0.0), vec4f(1.0));
}

@fragment
fn show(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let colour = canvas(vec2i(floor(position.xy - values.corner)));
  if values.is_straight == 0u || colour.a <= 0.0 {
    return colour;
  }
  return vec4f(clamp(colour.rgb / colour.a, vec3f(0.0), vec3f(1.0)), colour.a);
}

fn stepped(value: f32) -> f32 {
  if values.step == 0.0 {
    return value;
  }
  return round(value / values.step) * values.step;
}

@fragment
fn luma(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let colour = canvas(vec2i(floor(position.xy)));
  return vec4f(stepped(dot(values.rows[0], vec4f(colour.rgb, 1.0))), 0.0, 0.0, 1.0);
}

// Colour samples lie on every second column, and between two rows.
@fragment
fn chroma(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = vec2i(floor(position.xy)) * 2;
  var sum = vec3f(0.0);
  for (var y = 0; y < 2; y++) {
    sum += canvas(at + vec2i(-1, y)).rgb + 2.0 * canvas(at + vec2i(0, y)).rgb + canvas(at + vec2i(1, y)).rgb;
  }
  let colour = vec4f(sum / 8.0, 1.0);
  let one = stepped(dot(values.rows[values.row], colour));
  let two = stepped(dot(values.rows[min(values.row + 1u, 2u)], colour));
  return vec4f(one, two, 0.0, 1.0);
}
