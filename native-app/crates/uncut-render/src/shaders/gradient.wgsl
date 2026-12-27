const LINEAR = 0u;
const RADIAL = 1u;

struct Values {
  // From the texture's pixels to the shape's own: x axis, y axis, then the shift.
  to_shape: vec4f,
  shift: vec2f,
  kind: u32,
  count: u32,
  // The box the gradient spans: left, top, width and height.
  area: vec4f,
  // The middle as shares of the box.
  center: vec2f,
  // Of a radial gradient, as shares of the box.
  radius: vec2f,
  // In radians, clockwise from up.
  angle: f32,
  offsets: array<vec4f, 8>,
  // Premultiplied.
  colours: array<vec4f, 32>,
}
@group(0) @binding(0) var<uniform> values: Values;

fn place(at: vec2f) -> f32 {
  let size = values.area.zw;
  let from_center = at - values.area.xy - values.center * size;
  if values.kind == LINEAR {
    let way = vec2f(sin(values.angle), -cos(values.angle));
    let length = size.x * abs(way.x) + size.y * abs(way.y);
    return dot(at - values.area.xy - size / 2.0, way) / max(length, 1e-6) + 0.5;
  }
  if values.kind == RADIAL {
    return length(from_center / (values.radius * size));
  }
  // Metal's atan2 is wrong for a second argument of 0.
  let up = select(-from_center.y, 1e-4, from_center.y == 0.0);
  return fract((atan2(from_center.x, up) - values.angle) / 6.2831853);
}

@fragment
fn gradient(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = place(position.x * values.to_shape.xy + position.y * values.to_shape.zw + values.shift);
  var colour = values.colours[0];
  for (var i = 1u; i < values.count; i++) {
    let start = values.offsets[(i - 1u) / 4u][(i - 1u) % 4u];
    let stop = values.offsets[i / 4u][i % 4u];
    colour = mix(colour, values.colours[i], clamp((at - start) / max(stop - start, 1e-6), 0.0, 1.0));
  }
  return colour;
}
