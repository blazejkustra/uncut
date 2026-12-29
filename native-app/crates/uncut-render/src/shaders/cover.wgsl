// Where a layer shows, and how strongly.
struct Cover {
  // The edges of what is seen, left, top, right and bottom, in pixels of the canvas texture.
  seen: vec4f,
  // The edges of the box whose corners are round.
  frame: vec4f,
  // Leads from the canvas texture to an item's own box: x axis, y axis, then the shift.
  to_item: vec4f,
  shift: vec2f,
  // Pixels of the canvas texture per pixel of the item.
  item_scale: f32,
  radius: f32,
  // The part of the item that is uncovered, left, top, right and bottom, in its own pixels.
  uncovered: vec4f,
  opacity: f32,
  has_uncovered: u32,
  // The texture's corner in the canvas.
  origin: vec2f,
  // The size of the canvas texture.
  canvas: vec2f,
  // The shape in which a transition uncovers the layer, 0 for none, and how much of it, 0 to 1.
  reveal: u32,
  revealed: f32,
}

const SLATS = 6.0;
const QUARTER = 1.5707963;

// How much of the pixel around a point lies between edges.
fn share_between(at: vec2f, edges: vec4f) -> f32 {
  let inside = min(at + 0.5, edges.zw) - max(at - 0.5, edges.xy);
  let share = clamp(inside, vec2f(0.0), vec2f(1.0));
  return share.x * share.y;
}

// The angle from a point to the nearer edge of what a clock's hand has passed, at most 90 degrees.
fn angle_to_hand(share: f32, from_middle: vec2f) -> f32 {
  let round = 4.0 * QUARTER;
  // Metal's atan2 is wrong for a second argument of 0.
  let up = select(-from_middle.y, 1e-4, from_middle.y == 0.0);
  let turned = atan2(from_middle.x, up);
  let point = select(turned, turned + round, turned < 0.0);
  let hand = round * share;
  let angle = select(-min(point - hand, round - point), min(point, hand - point), point < hand);
  return clamp(angle, -QUARTER, QUARTER);
}

// How far a point is inside the edge of what a transition uncovers, in pixels. `Reveal::distance`.
fn uncovered_by(shape: u32, share: f32, size: vec2f, at: vec2f) -> f32 {
  let middle = size / 2.0;
  let from_middle = at - middle;
  let away = abs(from_middle);
  let radius = length(from_middle);
  switch shape {
    case 1u: { return share * size.x - at.x; }
    case 2u: { return at.x - (1.0 - share) * size.x; }
    case 3u: { return at.y - (1.0 - share) * size.y; }
    case 4u: { return share * size.y - at.y; }
    case 5u: { return share * length(middle) - radius; }
    case 6u: { return radius - (1.0 - share) * length(middle); }
    case 7u: { return share * middle.x - away.x; }
    case 8u: { return share * middle.y - away.y; }
    case 9u: { return min(share * middle.x - away.x, share * middle.y - away.y); }
    case 10u: { return (2.0 * share - away.x / middle.x - away.y / middle.y) / length(1.0 / middle); }
    case 11u: { return (2.0 * share - at.x / size.x - at.y / size.y) / length(1.0 / size); }
    case 12u: { return radius * sin(angle_to_hand(share, from_middle)); }
    default: {
      let slat = size.y / SLATS;
      return share * slat - (at.y - slat * floor(at.y / slat));
    }
  }
}

fn coverage(cover: Cover, at: vec2f) -> f32 {
  var share = share_between(at, cover.seen);
  if cover.radius > 0.0 {
    let r = cover.radius;
    let into = max(max(cover.frame.xy + r - at, at - cover.frame.zw + r), vec2f(0.0));
    share = min(share, clamp(r + 0.5 - length(into), 0.0, 1.0));
  }
  if cover.has_uncovered != 0u {
    let own = at.x * cover.to_item.xy + at.y * cover.to_item.zw + cover.shift;
    share *= share_between(own * cover.item_scale, cover.uncovered * cover.item_scale);
  }
  if cover.reveal != 0u {
    share *= clamp(uncovered_by(cover.reveal, cover.revealed, cover.canvas, at) + 0.5, 0.0, 1.0);
  }
  return share * cover.opacity;
}
