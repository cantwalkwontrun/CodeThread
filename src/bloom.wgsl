fn blur(tex:texture_2d<f32>,uv:vec2f)->vec3f{
    let d=vec2f(0.72)/vec2f(textureDimensions(tex));
    let e=d*vec2f(1.,-1.);
    return 0.25*(textureSample(tex,smp,uv+d).rgb+textureSample(tex,smp,uv-d).rgb+
        textureSample(tex,smp,uv+e).rgb+textureSample(tex,smp,uv-e).rgb);
}

// Align the texture pyramid with a full-frame render, even when the last
// tile slides to a non-aligned edge. Untiled axes retain the original UVs.
fn level_grid(dim:vec2f)->vec4f {
    let factor = max(floor(p.tile.zw / dim),vec2f(1.));
    let extent = max(floor(p.view.xy / factor),vec2f(1.));
    let span = max(p.view.xy - p.tile.zw,vec2f(1.));
    let origin = round((p.tile.xy / span) * (extent - dim));
    return vec4f(origin, extent);
}
fn remap_uv(uv:vec2f,src:vec2f,dst:vec2f)->vec2f {
    if all(p.view.xy == p.tile.zw) { return uv; }
    let a = level_grid(src);
    let b = level_grid(dst);
    let pixel = (uv*dst + b.xy) * (a.zw/b.zw) - a.xy;
    return select(uv, pixel/src, p.view.xy > p.tile.zw);
}
@fragment fn down(v:V)->@location(0) vec4f {
    let src = vec2f(textureDimensions(raw));
    let dst = max(floor(src*0.5),vec2f(1.));
    return vec4f(blur(raw,remap_uv(v.uv,src,dst)),1.);
}
fn halo_sample(tex:texture_2d<f32>,uv:vec2f)->vec3f {
    return blur(tex,remap_uv(uv,vec2f(textureDimensions(tex)),p.tile.zw));
}
