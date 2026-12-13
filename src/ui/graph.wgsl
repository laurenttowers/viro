struct Mark {
    @builtin(position) position: vec4f,
    @location(0) color: vec4f,
    @location(1) uv: vec2f,
};

@vertex
fn vs(@builtin(vertex_index) v: u32, @location(0) a: vec2f,
      @location(1) b: vec2f, @location(2) extent: vec2f, @location(3) color: vec4f) -> Mark {
    let corner = vec2f(f32(v >> 1u), f32(v & 1u)) * 2.0 - 1.0;
    let disk = all(a == b);
    let base = select(a, b, v >= 2u);
    let p = base + extent * select(vec2f(corner.y), corner, disk);
    return Mark(vec4f(p, 0.0, 1.0), color, select(vec2f(0.0), corner, disk));
}

@fragment
fn fs(m: Mark) -> @location(0) vec4f {
    let d = dot(m.uv, m.uv);
    let aa = max(fwidth(d), 0.001);
    return m.color * (1.0 - smoothstep(1.0 - aa * 0.5, 1.0 + aa * 0.5, d));
}

