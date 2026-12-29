const MOST_LAMPS = 8;
const SHADOW_SIDE = 2048.0;
// For each of the four samples of a pixel.
const SHADOW_TAPS = 8;
const SHADOW_SOFTNESS = 5.0;
const PI = 3.14159265;

struct Lamp {
  // w is 1 for a point.
  place: vec4f,
  color: vec4f,
}

struct World {
  view: mat4x4f,
  sun: mat4x4f,
  eye: vec3f,
  // Of a pixel of the shadow map, in the world.
  grain: f32,
  lamps: u32,
  // 0 for none, 1 for the studio, 2 for soft light from everywhere.
  environment: u32,
  // The lamp that casts a shadow, or -1.
  caster: i32,
  // Pixels for each pixel of the canvas, so that highlights are as soft at every size.
  fineness: f32,
  lamp: array<Lamp, MOST_LAMPS>,
}

struct Solid {
  place: mat4x4f,
  normals: mat4x4f,
  color: vec4f,
  emissive: vec4f,
  metalness: f32,
  roughness: f32,
  is_unlit: u32,
  has_map: u32,
  // Its faces go the other way round.
  is_mirrored: u32,
}

@group(0) @binding(0) var<uniform> world: World;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(1) @binding(0) var<uniform> solid: Solid;
@group(2) @binding(0) var map: texture_2d<f32>;
@group(2) @binding(1) var map_sampler: sampler;

struct Seen {
  @builtin(position) position: vec4f,
  @location(0) @interpolate(perspective, sample) world: vec3f,
  @location(1) @interpolate(perspective, sample) normal: vec3f,
  @location(2) @interpolate(perspective, sample) uv: vec2f,
}

@vertex
fn place(@location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f) -> Seen {
  let at = solid.place * vec4f(p, 1.0);
  return Seen(world.view * at, at.xyz, (solid.normals * vec4f(n, 0.0)).xyz, uv);
}

@vertex
fn place_in_shadow(@location(0) p: vec3f, @location(1) n: vec3f, @location(2) uv: vec2f) -> @builtin(position) vec4f {
  return world.sun * solid.place * vec4f(p, 1.0);
}

fn softbox(way: vec3f, middle: vec3f, half_size: vec2f, blur: f32) -> f32 {
  let z = normalize(middle);
  let x = normalize(cross(vec3f(0.0, 1.0, 0.001), z));
  let y = cross(z, x);
  let depth = dot(way, z);
  if depth <= 0.0 { return 0.0; }
  let p = vec2f(dot(way, x), dot(way, y)) / max(depth, 0.05);
  let edge = 0.03 + blur * 1.6;
  let inside = vec2f(1.0) - smoothstep(half_size - edge, half_size + edge, abs(p));
  let spread = half_size.x * half_size.y / ((half_size.x + edge * 0.5) * (half_size.y + edge * 0.5));
  return inside.x * inside.y * mix(1.0, spread, blur);
}

fn soft_light(way: vec3f) -> vec3f {
  return mix(vec3f(0.34, 0.33, 0.33), vec3f(0.92, 0.95, 1.0), smoothstep(-1.0, 1.0, way.y));
}

fn surroundings(way: vec3f, roughness: f32) -> vec3f {
  if world.environment == 0u { return vec3f(0.0); }
  if world.environment == 2u { return soft_light(way); }
  let blur = roughness * roughness;
  var light = mix(vec3f(0.035, 0.035, 0.04), vec3f(0.16, 0.17, 0.19), smoothstep(-1.0, 1.0, way.y));
  light += vec3f(1.0, 0.98, 0.95) * 7.0 * softbox(way, vec3f(0.35, 1.0, 0.25), vec2f(0.9, 0.55), blur);
  light += vec3f(0.92, 0.96, 1.0) * 4.2 * softbox(way, vec3f(-1.0, 0.25, 0.35), vec2f(0.28, 1.1), blur);
  light += vec3f(1.0, 0.97, 0.93) * 3.2 * softbox(way, vec3f(1.0, 0.1, 0.55), vec2f(0.16, 1.2), blur);
  light += vec3f(1.0) * 1.1 * softbox(way, vec3f(0.1, 0.35, 1.0), vec2f(0.75, 0.2), blur);
  light += vec3f(0.8, 0.88, 1.0) * 2.6 * softbox(way, vec3f(-0.4, 0.3, -1.0), vec2f(0.8, 0.3), blur);
  return light;
}

fn light_from_around(n: vec3f) -> vec3f {
  if world.environment == 0u { return vec3f(0.0); }
  if world.environment == 2u { return soft_light(n); }
  var light = mix(vec3f(0.10, 0.10, 0.11), vec3f(0.52, 0.53, 0.56), smoothstep(-1.0, 1.0, n.y));
  light += vec3f(1.0, 0.98, 0.95) * 0.75 * pow(max(dot(n, normalize(vec3f(0.35, 1.0, 0.25))), 0.0), 1.5);
  light += vec3f(0.92, 0.96, 1.0) * 0.4 * max(dot(n, normalize(vec3f(-1.0, 0.25, 0.35))), 0.0);
  light += vec3f(0.35) * max(n.z, 0.0);
  return light;
}

fn reflected_share(f0: vec3f, roughness: f32, facing: f32) -> vec3f {
  let r = roughness * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
  let a = min(r.x * r.x, exp2(-9.28 * facing)) * r.x + r.y;
  let ab = vec2f(-1.04, 1.04) * a + r.zw;
  return f0 * ab.x + ab.y;
}

fn lit_share(at: vec3f, n: vec3f, pixel: vec2f, sample: u32) -> f32 {
  let p = world.sun * vec4f(at + n * world.grain * 2.0, 1.0);
  let uv = p.xy * vec2f(0.5, -0.5) + 0.5;
  if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return 1.0; }
  let depth = clamp(p.z - 0.0008, 0.0, 1.0);
  let turn = fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715))) + f32(sample) / 4.0) * 2.0 * PI;
  var sum = 0.0;
  for (var tap = 0; tap < SHADOW_TAPS; tap++) {
    let r = sqrt((f32(tap) + 0.5) / f32(SHADOW_TAPS)) * SHADOW_SOFTNESS / SHADOW_SIDE;
    let a = f32(tap) * 2.399963 + turn;
    sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + r * vec2f(cos(a), sin(a)), depth);
  }
  return sum / f32(SHADOW_TAPS);
}

fn from_lamp(n: vec3f, eye: vec3f, light: vec3f, diffuse: vec3f, f0: vec3f, rough: f32) -> vec3f {
  let nl = max(dot(n, light), 0.0);
  if nl <= 0.0 { return vec3f(0.0); }
  let between = normalize(light + eye);
  let nh = max(dot(n, between), 0.0);
  let nv = max(dot(n, eye), 1e-3);
  let a2 = rough * rough;
  let d = a2 / (PI * pow(nh * nh * (a2 - 1.0) + 1.0, 2.0));
  let g = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2));
  let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(eye, between), 0.0), 5.0);
  return nl * (diffuse * (1.0 - f) / PI + d * g * f);
}

// Khronos' neutral tone curve: colours stay as they are up to 0.8.
fn within_range(c: vec3f) -> vec3f {
  let start = 0.8 - 0.04;
  let low = min(c.r, min(c.g, c.b));
  let offset = select(0.04, low - 6.25 * low * low, low < 0.08);
  let color = c - offset;
  let peak = max(color.r, max(color.g, color.b));
  if peak < start { return color; }
  let room = 1.0 - start;
  let next = 1.0 - room * room / (peak + room - start);
  let g = 1.0 - 1.0 / (0.15 * (peak - next) + 1.0);
  return mix(color * next / peak, vec3f(next), g);
}

fn encoded(c: vec3f) -> vec3f {
  return select(1.055 * pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}

fn decoded(c: vec3f) -> vec3f {
  return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

// The mean of the map under one pixel. One tap reads two texels each way.
fn on_map(uv: vec2f, right: vec2f, down: vec2f) -> vec4f {
  let size = vec2f(textureDimensions(map));
  let across = clamp(i32(ceil(length(right * size) / 2.0)), 1, 8);
  let along = clamp(i32(ceil(length(down * size) / 2.0)), 1, 8);
  var sum = vec4f(0.0);
  for (var row = 0; row < along; row++) {
    for (var column = 0; column < across; column++) {
      let step = (vec2f(f32(column), f32(row)) + 0.5) / vec2f(f32(across), f32(along)) - 0.5;
      sum += textureSampleLevel(map, map_sampler, uv + right * step.x + down * step.y, 0.0);
    }
  }
  return sum / f32(across * along);
}

@fragment
fn shine(seen: Seen, @builtin(front_facing) is_front: bool, @builtin(sample_index) sample: u32) -> @location(0) vec4f {
  let right = dpdx(seen.uv);
  let down = dpdy(seen.uv);
  let bend = length(fwidth(normalize(seen.normal))) * world.fineness;
  var alpha = solid.color.a;
  var paint = vec4f(1.0);
  if solid.has_map != 0u {
    paint = on_map(seen.uv, right, down);
    if paint.a < 0.002 { discard; }
  }
  if solid.is_unlit != 0u {
    return vec4f(paint.rgb * solid.color.rgb, paint.a) * alpha;
  }
  var albedo = decoded(solid.color.rgb);
  if solid.has_map != 0u {
    albedo *= decoded(clamp(paint.rgb / paint.a, vec3f(0.0), vec3f(1.0)));
    alpha *= paint.a;
  }
  let eye = normalize(world.eye - seen.world);
  var n = normalize(seen.normal);
  if is_front == (solid.is_mirrored != 0u) { n = -n; }
  let rough = clamp(sqrt(solid.roughness * solid.roughness + bend * bend * 0.25), 0.05, 1.0);
  let f0 = mix(vec3f(0.04), albedo, solid.metalness);
  let diffuse = albedo * (1.0 - solid.metalness);
  let facing = max(dot(n, eye), 1e-3);
  let share = reflected_share(f0, rough, facing);
  var c = surroundings(reflect(-eye, n), rough) * share + light_from_around(n) * diffuse * (1.0 - share);
  for (var i = 0u; i < world.lamps; i++) {
    let lamp = world.lamp[i];
    var light = normalize(lamp.place.xyz);
    var strength = 1.0;
    if lamp.place.w > 0.5 {
      let way = lamp.place.xyz - seen.world;
      light = normalize(way);
      strength = 1.0 / max(dot(way, way), 0.01);
    }
    if world.caster == i32(i) { strength *= lit_share(seen.world, n, floor(seen.position.xy), sample); }
    c += from_lamp(n, eye, light, diffuse, f0, rough * rough) * lamp.color.rgb * strength;
  }
  c += decoded(solid.emissive.rgb) * solid.emissive.a;
  return vec4f(encoded(within_range(c)) * alpha, alpha);
}
