struct Target {
  // Pixels of the target.
  size: vec2f,
  opacity: f32,
}
@group(0) @binding(0) var<uniform> target_values: Target;

struct Seen {
  @builtin(position) position: vec4f,
  // In the piece's own square, from -0.5 to 0.5.
  @location(0) at: vec2f,
  @location(1) @interpolate(flat) colour: vec4f,
  // How far one pixel is in the square, in each direction.
  @location(2) @interpolate(flat) pixel: vec4f,
  @location(3) @interpolate(flat) is_round: f32,
}

// Room around a piece for the pixels it covers in part.
const ROOM = 1.0;

@vertex
fn spread(
  @builtin(vertex_index) index: u32,
  @location(0) axes: vec4f,
  @location(1) middle: vec2f,
  @location(2) colour: vec4f,
  @location(3) is_round: f32,
) -> Seen {
  let corner = vec2f(f32(index & 1u), f32(index >> 1u)) - 0.5;
  let across = max(length(axes.xy), 1e-4);
  let down = max(length(axes.zw), 1e-4);
  let at = corner * (1.0 + 2.0 * ROOM / vec2f(across, down));
  let place = middle + axes.xy * at.x + axes.zw * at.y;
  let clip = place / target_values.size * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
  return Seen(vec4f(clip, 0.0, 1.0), at, colour, vec4f(across, down, 0.0, 0.0), is_round);
}

const STEPS = 4;

// How much of the pixel a round piece covers, from a grid of points within it.
fn round_share(at: vec2f, pixel: vec2f) -> f32 {
  var share = 0.0;
  for (var row = 0; row < STEPS; row++) {
    for (var column = 0; column < STEPS; column++) {
      let step = (vec2f(f32(column), f32(row)) + 0.5) / f32(STEPS) - 0.5;
      let point = at + step * pixel;
      let from_middle = max(length(point), 1e-5);
      let outside = (from_middle - 0.5) * length(point / pixel) / from_middle;
      share += clamp(0.5 - outside * f32(STEPS), 0.0, 1.0);
    }
  }
  return share / f32(STEPS * STEPS);
}

@fragment
fn piece(seen: Seen) -> @location(0) vec4f {
  let sides = seen.pixel.xy;
  // How much of the pixel lies within the edges, in both directions.
  let inside = min((0.5 - abs(seen.at)) * sides + 0.5, min(sides, vec2f(1.0)));
  let square = clamp(inside.x, 0.0, 1.0) * clamp(inside.y, 0.0, 1.0);
  let share = select(square, round_share(seen.at, 1.0 / sides), seen.is_round > 0.5);
  let alpha = seen.colour.a * share * target_values.opacity;
  return vec4f(seen.colour.rgb * alpha, alpha);
}
