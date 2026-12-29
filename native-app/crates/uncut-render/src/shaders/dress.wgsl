struct Values {
  // Straight alpha.
  shadow: vec4f,
  // Light, alpha 0 for the picture's own colours.
  glow: vec4f,
  // By which the shadow lies elsewhere, in pixels.
  shift: vec2f,
  strength: f32,
  // Adds its colours to whatever comes beneath.
  is_light: u32,
  // Of a mix: the first pixel of the picture in the target.
  corner: vec2f,
  opacity: f32,
  mode: u32,
}
@group(0) @binding(0) var<uniform> values: Values;

@fragment
fn masked(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = vec2i(position.xy);
  return textureLoad(first, at, 0) * textureLoad(second, at, 0).a;
}

// The picture, its blurred copy for the shadow, and the one for the glow.
@fragment
fn dressed(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = vec2i(position.xy);
  let picture = textureLoad(first, at, 0);
  let shade_at = (position.xy - values.shift) / vec2f(textureDimensions(second));
  let shade = textureSampleLevel(second, smooth_sampler, shade_at, 0.0).a * values.shadow.a;
  let around = textureLoad(third, at, 0);
  let light = mix(around.rgb, values.glow.rgb * around.a, values.glow.a) * values.strength;
  let behind = vec4f(values.shadow.rgb * shade + light, shade);
  let colour = picture + behind * (1.0 - picture.a);
  return select(colour, vec4f(colour.rgb, 0.0), values.is_light != 0u);
}

fn hard(below: vec3f, above: vec3f) -> vec3f {
  return select(1.0 - 2.0 * (1.0 - below) * (1.0 - above), 2.0 * below * above, above <= vec3f(0.5));
}

fn soft(below: vec3f, above: vec3f) -> vec3f {
  let root = select(sqrt(below), ((16.0 * below - 12.0) * below + 4.0) * below, below <= vec3f(0.25));
  let darker = below - (1.0 - 2.0 * above) * below * (1.0 - below);
  return select(below + (2.0 * above - 1.0) * (root - below), darker, above <= vec3f(0.5));
}

fn mixture(below: vec3f, above: vec3f) -> vec3f {
  switch values.mode {
    case 1u: { return below * above; }
    case 2u: { return below + above - below * above; }
    case 3u: { return hard(above, below); }
    case 4u: { return min(below, above); }
    case 5u: { return max(below, above); }
    case 6u: { return abs(below - above); }
    case 7u: { return soft(below, above); }
    case 8u: { return hard(below, above); }
    default: { return above; }
  }
}

fn straight(colour: vec4f) -> vec3f {
  return clamp(colour.rgb / max(colour.a, 1e-5), vec3f(0.0), vec3f(1.0));
}

// The picture beneath, then the one that is mixed in.
@fragment
fn mixed(@builtin(position) position: vec4f) -> @location(0) vec4f {
  let at = vec2i(position.xy - values.corner);
  let below = textureLoad(first, at, 0);
  let above = textureLoad(second, at, 0) * values.opacity;
  let both = mixture(straight(below), straight(above)) * above.a * below.a;
  let colour = above.rgb * (1.0 - below.a) + both + below.rgb * (1.0 - above.a);
  return vec4f(colour, above.a + below.a * (1.0 - above.a));
}
