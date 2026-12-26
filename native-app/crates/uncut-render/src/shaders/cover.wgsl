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
}

// How much of the pixel around a point lies between edges.
fn share_between(at: vec2f, edges: vec4f) -> f32 {
  let inside = min(at + 0.5, edges.zw) - max(at - 0.5, edges.xy);
  let share = clamp(inside, vec2f(0.0), vec2f(1.0));
  return share.x * share.y;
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
  return share * cover.opacity;
}
