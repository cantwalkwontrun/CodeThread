struct Params {
    view:vec4f, size:vec4f, angles:vec4f, light:vec4f, palette:array<vec4f,9>, tile:vec4f, shape:vec4f, camera:vec4f,
}
@group(0) @binding(0) var<uniform> p:Params;
@group(0) @binding(1) var smp:sampler;
@group(0) @binding(2) var raw:texture_2d<f32>;
@group(0) @binding(3) var soft:texture_2d<f32>;
@group(0) @binding(4) var mid:texture_2d<f32>;
@group(0) @binding(5) var far:texture_2d<f32>;
@group(0) @binding(6) var mist:texture_2d<f32>;
struct V { @builtin(position) pos:vec4f, @location(0) uv:vec2f }
@vertex fn full(@builtin(vertex_index) id:u32)->V{
    let uv=vec2f(f32((id<<1u)&2u),f32(id&2u));
    return V(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}
fn blur(tex:texture_2d<f32>,uv:vec2f)->vec3f{
    let d=vec2f(0.72)/vec2f(textureDimensions(tex));
    let e=d*vec2f(1.,-1.);
    return 0.25*(textureSample(tex,smp,uv+d).rgb+textureSample(tex,smp,uv-d).rgb+
        textureSample(tex,smp,uv+e).rgb+textureSample(tex,smp,uv-e).rgb);
}
@fragment fn down(v:V)->@location(0) vec4f{return vec4f(blur(raw,v.uv),1.);}
@fragment fn combine(v:V)->@location(0) vec4f{
    let uv=v.uv;
    let base=textureSample(raw,smp,uv).rgb;
    var halo=vec3f(0.);
    if p.light.y>0. {
        halo=0.24*blur(soft,uv)+0.34*blur(mid,uv)+0.43*blur(far,uv)+0.55*blur(mist,uv);
    }
    let pixel=v.pos.xy+p.tile.xy;
    let r=length((pixel/p.view.xy-0.5)*vec2f(1.35,1.6));
    let bg=p.palette[0].rgb*(1.-0.57*smoothstep(0.12,1.,r));
    let light=max(vec3f(0.),p.light.x*(base+p.light.y*halo));
    let tone=1.-exp(-light);
    let peak=max(light.r,max(light.g,light.b));
    let comp=mix(tone,light/max(peak,1.),0.37*smoothstep(1.,3.,peak));
    let noise=fract(52.982*fract(dot(pixel,vec2f(0.06711056,0.00583715))))-0.5;
    if p.shape.y>0.5 {
        let alpha=clamp(max(comp.r,max(comp.g,comp.b)),0.,1.);
        if p.shape.y>1.5{return vec4f(comp/max(alpha,0.00001),alpha);}
        return vec4f(p.palette[0].rgb*(1.-alpha)+comp,1.);
    }
    return vec4f(bg+(1.-bg)*comp+noise/255.,1.);
}
