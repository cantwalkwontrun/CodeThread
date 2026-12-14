struct Params {
    view: vec4f, // output dimensions, pixel scale, phase
    size: vec4f, // samples, strands, seed, width
    angles: vec4f,
    light: vec4f,
    palette: array<vec4f,9>, tile:vec4f, shape:vec4f, camera:vec4f,
}
struct Section {
    center: vec4f,
    normal: vec4f,
    forward: vec4f,
    signals: vec4f,
    back: vec4f,
}
struct Point { xy: vec2f, pad: vec2f, color: vec4f }
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage,read> spine: array<Section>;
@group(0) @binding(2) var<storage,read_write> points: array<Point>;
@group(0) @binding(4) var<storage,read> routes:array<vec4f>;
fn hash(x:u32)->f32{
    var a=x^bitcast<u32>(p.size.z);
    a=(a^(a>>16u))*0x7feb352du;
    a=(a^(a>>15u))*0x846ca68bu;
    return f32(a^(a>>16u))/4294967296.;
}
fn rot(v:vec2f,t:f32)->vec2f{
    let c=cos(t);let s=sin(t);
    return vec2f(c*v.x-s*v.y,s*v.x+c*v.y);
}
@compute @workgroup_size(128)
fn weave(@builtin(global_invocation_id) gid:vec3u){
    let n=u32(p.size.x);
    let id=gid.x/n;
    if id>=u32(p.size.y){return;}
    let i=gid.x%n;
    let k=spine[i];
    let lane=id%4u;
    let a=hash(17u*id+3u);
    let b=hash(17u*id+4u);
    let c=hash(17u*id+5u);
    let d=hash(17u*id+6u);
    let sign=select(-1.,1.,(id/4u)%2u==0u);
    let u=f32(i)/p.size.x*6.2831853;
    let t=p.view.w*6.2831853;
    let flutter=sin(t*(1.+floor(c*3.))+a*6.283+u*5.)*0.14+cos(u*11.-2.*t+6.283*b)*0.062;
    var angle=sign*k.signals.w+6.2831853*a+p.angles.w*flutter;
    let route=routes[id];
    var intensity=1.;
    if route.z>0. {
        let home=cos(u-route.x*6.2831853);
        let dest=cos(u-route.y*6.2831853);
        let near=pow(max(0.,home),10.);
        let there=pow(max(0.,dest),10.);
        angle+=sign*(0.88*home-0.67*dest)+route.x*6.2831853;
        if route.w<0. {angle+=sign*6.2831853*near;}
        if route.w>1. {angle+=1.1*sin(t+6.2831853*a)*near;}
        intensity=0.68+route.z*(near+there)*0.83;
    }
    let circle=vec2f(cos(angle),sin(angle));
    let cell=mix(circle,circle/max(abs(circle.x),abs(circle.y)),p.shape.x);
    let rho=0.32+0.68*sqrt(b);
    let split=k.normal.w;
    let env=k.normal.z;
    let shell=smoothstep(0.60,0.96,hash(17u*id+8u));
    let arch=mix(env+0.012,0.77+0.23*env+0.17*sin(u*6.+t),shell);
    let r=k.signals.z*rho*arch*(1.-0.73*min(split,1.));
    let lanePos=(f32(lane)-1.5)*split;
    let offset=cell*r+vec2f(48.,22.)*lanePos;
    var v=k.center+vec4f(offset.x*k.normal.xy,offset.y,0.56*r*sin(angle+u*2.+a*2.));
    // True orthogonal plane rotations, followed by two central projections.
    let xw=rot(v.xw,p.angles.x);v.x=xw.x;v.w=xw.y;
    let yz=rot(v.yz,p.angles.y);v.y=yz.x;v.z=yz.y;
    let zw=rot(v.zw,p.angles.z);v.z=zw.x;v.w=zw.y;
    var q=v.xyz*(2450./(2450.-v.w));
    // Orbit the 3D projection about its centre before the perspective divide.
    let yaw=rot(q.xz,-p.camera.x);q.x=yaw.x;q.z=yaw.y;
    let tilt=rot(q.yz,-p.camera.y);q.y=tilt.x;q.z=tilt.y;
    let pos=q.xy*(2750./(2750.-q.z))*p.camera.z;
    let depth=clamp(0.53+q.z/490.,0.,1.);
    let shade=0.24+1.03*depth;
    let pc=p.palette;
    let ramp=clamp(0.55+pos.x/1170.+0.14*sin(u*3.+a*3.),0.,1.);
    let cold=mix(pc[3].rgb,mix(pc[1].rgb,pc[2].rgb,b*b),ramp);
    var color=mix(cold,pc[8].rgb,c*c*0.38);
    if d>0.951{color=mix(pc[6].rgb,pc[4].rgb,b);}
    let wave=pow(0.5+0.5*cos(u*8.-sign*t*4.+b*6.28),8.);
    let forward=k.forward[lane]*select(0.09,1.,sign>0.);
    let back=k.back[lane]*select(0.08,0.64,sign<0.);
    let impulse=(forward+back)*(0.095+4.6*pow(c,9.))*p.light.z;
    let node=k.signals.y*(1.-shell);
    let hot=mix(pc[5].rgb,pc[7].rgb,clamp(impulse,0.,1.));
    color=mix(color,pc[5].rgb,node*0.94);
    let luminosity=(0.064+0.31*pow(d,4.)+0.065*wave)*(0.74+0.43*b);
    let tint=color*luminosity*shade+hot*(impulse*0.93+node*0.082);
    points[gid.x].xy=pos*p.view.z*p.light.w;
    points[gid.x].color=vec4f(tint*intensity,0.);
}
@group(0) @binding(3) var<storage,read> path:array<Point>;
struct Strand {
    @builtin(position) pos:vec4f,
    @location(0) tint:vec3f,
    @location(1) edge:f32,
}
@vertex fn strand(@builtin(vertex_index) idx:u32,@builtin(instance_index) id:u32)->Strand{
    let n=u32(p.size.x);
    let i=(idx/2u)%n;
    let offset=id*n;
    let pt=path[offset+i];
    let delta=path[offset+(i+1u)%n].xy-path[offset+(i+n-1u)%n].xy;
    let normal=vec2f(-delta.y,delta.x)/max(length(delta),0.00001);
    let extent=0.5*p.size.w*p.view.z+0.85;
    let edge=select(-extent,extent,idx%2u==1u);
    let offsetTile=(p.view.xy-p.tile.zw)*0.5-p.tile.xy;
    let ndc=(pt.xy+normal*edge+offsetTile)*vec2f(2.,-2.)/p.tile.zw;
    return Strand(vec4f(ndc,0.,1.),pt.color.rgb,edge);
}
@fragment fn fiber(s:Strand)->@location(0) vec4f{
    let w=p.size.w*p.view.z;
    let coverage=clamp(0.5*w+0.65-abs(s.edge),0.,min(1.,w));
    return vec4f(s.tint*coverage,0.);
}
