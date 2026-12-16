struct Params {
    view:vec4f, size:vec4f, angles:vec4f, light:vec4f, palette:array<vec4f,9>, tile:vec4f, shape:vec4f, camera:vec4f,
    optics:vec4f, // taper, contrast, grade, aperture
    jitter:vec4f, // pixel offset, normalization, focus depth
    lens:vec4f, // aperture offset, family, auto framing
    winding:vec4f, frequency:vec4f, amplitude:vec4f, phase:vec4f, harmonic:vec4f,
    monitor:vec4f, film:vec4f, signal:vec4f, grade:vec4f, clock:vec4f,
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
fn composite(v:V)->vec4f{
    let uv=v.uv;
    // Heavy overlap can saturate an additive RGBA16F attachment. Cap at
    // the largest finite half value before zero-bloom multiplication or division.
    let base=min(textureSample(raw,smp,uv).rgb,vec3f(65504.));
    var halo=vec3f(0.);
    if p.light.y>0. || (p.film.w>0. && p.film.x>0.) {
        halo=0.24*blur(soft,uv)+0.34*blur(mid,uv)+0.43*blur(far,uv)+0.55*blur(mist,uv);
    }
    let pixel=v.pos.xy+p.tile.xy;
    let r=length((pixel/p.view.xy-0.5)*vec2f(1.35,1.6));
    let bg=p.palette[0].rgb*(1.-0.57*smoothstep(0.12,1.,r));
    var light=max(vec3f(0.),p.light.x*(base+p.light.y*min(halo,vec3f(65504.))));
    // Offsets are in full-frame coordinates so crops and tiles share one raster.
    if p.film.w>0. {
        let amount=p.film.w;
        let step=vec2f(p.view.z)/vec2f(textureDimensions(raw));
        let raster=pixel/max(p.view.z,0.75);
        if p.signal.z>0. || p.monitor.z>0. {
            var centre=uv;
            if p.signal.z>0. {
                let turn=p.clock.x*6.2831853;
                let row=floor(raster.y/5.);
                let drift=sin(row*0.087+turn*7.)*sin(row*0.52-turn*3.);
                centre+=step*vec2f(6.*drift*p.signal.z,0.);
            }
            let sep=step*vec2f(7.*p.monitor.z,0.);
            var displaced=base;
            if p.signal.z>0. {displaced=textureSampleLevel(raw,smp,centre,0.).rgb;}
            if p.monitor.z>0. {
                displaced.r=textureSampleLevel(raw,smp,centre+sep,0.).r;
                displaced.b=textureSampleLevel(raw,smp,centre-sep,0.).b;
            }
            light=max(vec3f(0.),light+amount*p.light.x*(min(displaced,vec3f(65504.))-base));
        }
        if p.monitor.w>0. {
            var streak=vec3f(0.);
            for(var i=1;i<=16;i++){
                let delta=vec2f(f32(i)*step.x*4.,0.);
                streak+=(textureSampleLevel(raw,smp,uv+delta,0.).rgb+textureSampleLevel(raw,smp,uv-delta,0.).rgb)*(1.-f32(i)/17.);
            }
            light+=streak*amount*p.light.x*p.monitor.w*vec3f(0.065,0.10,0.16);
        }
        light+=p.film.x*amount*vec3f(0.95,0.27,0.11)*dot(min(halo,vec3f(65504.)),vec3f(0.25,0.65,0.1))*p.light.x;
        if p.signal.w>0. {
            let ghost=textureSampleLevel(raw,smp,uv-step*vec2f(10.,1.),0.).rgb;
            light+=amount*p.signal.w*p.light.x*vec3f(0.21,0.58,0.76)*ghost;
        }
        if p.grade.x>0. {
            let d=step*1.6;
            let e=d*vec2f(1.,-1.);
            let spread=textureSampleLevel(raw,smp,uv+d,0.).rgb+textureSampleLevel(raw,smp,uv-d,0.).rgb+
                textureSampleLevel(raw,smp,uv+e,0.).rgb+textureSampleLevel(raw,smp,uv-e,0.).rgb;
            light=mix(light,0.48*light+0.22*p.light.x*spread,amount*p.grade.x);
        }
        if p.signal.x>0. {
            let cell=fract(raster/5.)-0.5;
            light*=1.-amount*p.signal.x*0.94*smoothstep(0.22,0.56,length(cell));
        }
        if p.signal.y>0. {
            let band=abs(fract(pixel.y/p.view.y-3.*p.clock.x+0.5)-0.5);
            light*=1.+amount*p.signal.y*(1.65*(1.-smoothstep(0.,0.09,band))-0.18);
        }
        var screen=vec3f(1.);
        if p.monitor.x>0. || p.monitor.y>0. {
        // Integrate the carrier across each pixel to suppress aliasing.
        let halfPhase=0.78539816/max(p.view.z,0.75);
        let carrier=0.5*sin(halfPhase)/halfPhase;
        if p.monitor.x>0. {let scan=0.5+carrier*cos(raster.y*1.5707963);
        screen*=1.-0.72*p.monitor.x*scan;}
        if p.monitor.y>0. {let mask=vec3f(0.5)+carrier*cos(vec3f(raster.x*1.5707963)+vec3f(0.,2.0944,4.18879));
        screen*=1.-0.53*p.monitor.y*mask;}
        }
        var grain=0.;
        if p.film.y>0. {
            let cell=vec2u(floor(raster));
            var state=cell.x+65536u*cell.y+(bitcast<u32>(p.shape.w)-0x3f800000u)*0x9e3779b9u;
            state=(state^(state>>16u))*0x7feb352du;
            state=(state^(state>>15u))*0x846ca68bu;
            grain=f32(state^(state>>16u))/4294967296.-0.5;
        }
        light*=mix(vec3f(1.),screen*(1.+grain*p.film.y*1.38)*(1.-p.film.z*smoothstep(0.2,1.,r)),amount);
        light=clamp(light,vec3f(0.),vec3f(65504.));
        let luma=dot(light,vec3f(0.2126,0.7152,0.0722));
        light=mix(light,vec3f(luma),amount*p.grade.y);
        if p.grade.z>0. {
            let tint=mix(vec3f(0.36,1.09,1.68),vec3f(1.55,0.88,0.42),smoothstep(0.04,0.86,luma));
            light=mix(light,tint*luma,amount*p.grade.z);
        }
        if p.grade.w>0. {
            // Quantise in log space to retain faint strands and HDR highlights.
            let bands=round(log2(1.+64.*light)*1.5);
            light=mix(light,(exp2(bands/1.5)-1.)/64.,amount*p.grade.w);
        }
        light=min(light,vec3f(65504.));
    }
    if p.optics.z==1. {light*=vec3f(1.17,0.96,0.74);}
    if p.optics.z==2. {light*=vec3f(0.76,1.04,1.23);}
    if p.optics.z==3. {light=vec3f(dot(light,vec3f(0.2126,0.7152,0.0722)));}
    if p.optics.z==4. {light*=mix(vec3f(0.65,1.11,1.19),vec3f(1.25,0.91,0.70),smoothstep(0.12,1.,max(light.r,max(light.g,light.b))));}
    if p.optics.y!=1. {light=0.18*pow(light/0.18,vec3f(p.optics.y));}
    if p.shape.z==2. {
        // OpenEXR keeps scene-linear energy and premultiplied transparency.
        let alpha=1.-exp(-max(light.r,max(light.g,light.b)));
        if p.shape.y>1.5 {return vec4f(light,alpha);}
        if p.shape.y>0.5 {return vec4f(pow(p.palette[0].rgb,vec3f(2.2))*(1.-alpha)+light,1.);}
        return vec4f(pow(bg,vec3f(2.2))+light,1.);
    }
    let tone=1.-exp(-light);
    let peak=max(light.r,max(light.g,light.b));
    let comp=mix(tone,light/max(peak,1.),0.37*smoothstep(1.,3.,peak));
    let noise=fract(52.982*fract(dot(pixel,vec2f(0.06711056,0.00583715))))-0.5;
    if p.shape.y>0.5 {
        let alpha=clamp(max(comp.r,max(comp.g,comp.b)),0.,1.);
        if p.shape.y>1.5{return vec4f(comp/max(alpha,0.00001),alpha);}
        return vec4f(p.palette[0].rgb*(1.-alpha)+comp,1.);
    }
    return vec4f(bg+(1.-bg)*comp+noise/select(255.,65535.,p.shape.z==1.),1.);
}

@fragment fn combine(v:V)->@location(0) vec4f{return min(composite(v),vec4f(65504.));}
@fragment fn png16(v:V)->@location(0) vec4u{return vec4u(round(clamp(composite(v),vec4f(0.),vec4f(1.))*65535.));}
