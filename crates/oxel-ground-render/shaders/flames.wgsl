// Burning jets. Each is marched through a box around it, up to what stands in
// front of its far end. See `flames.rs` for what the numbers mean.
struct FlameOut {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(flat) at:vec4f,
    @location(2) @interpolate(flat) way:vec4f,
    @location(3) @interpolate(flat) form:vec4f,
    @location(4) @interpolate(flat) body:vec4f,
    @location(5) @interpolate(flat) spots:vec4f,
    @location(6) @interpolate(flat) tail:vec4f,
    @location(7) @interpolate(flat) mouth:vec4f,
}
/// Light of the sun for the picture over what it brings in W/m², which a flame
/// counts in too: 172, 149 and 164 in its bands of red, green and blue.
const FLAME_LIGHT=vec3f(0.0259,0.0266,0.0234);
const FLAME_CELLS=7;
/// Half the width of the gas a way along it. At the nozzle its edge turns by `form.y`,
/// and from there it tends to the width that it has with the pressure outside.
fn flame_opens(form:vec4f, exit:f32, width:f32, s:f32)->f32 {
    let more=0.5*(width-exit);
    return 0.5*exit+more*(1.-exp(-s*abs(tan(clamp(form.y,-0.5,1.1)))/max(abs(more),1e-3)));
}
/// The same with the air that it drags in, without the bulges of its shocks. Its hot
/// part ends in a tip.
fn flame_reach(form:vec4f, exit:f32, width:f32, s:f32)->f32 {
    let x=clamp(s/form.x,0.,1.);
    return flame_opens(form,exit,width,s)*(1.+1.15*x)*sqrt(max(0.,1.-x*x*x));
}
/// How far the ground carries it outwards until it has burned, from where it meets
/// that. A sheet takes in more air for each metre than a jet.
fn flame_spreads(length:f32, ground:f32)->f32 {
    return select(0.,(length-ground)/1.5,ground>0.&&ground<length);
}
@vertex fn flame_vs(@builtin(vertex_index) i:u32, @location(0) at:vec4f, @location(1) way:vec4f,
    @location(2) form:vec4f, @location(3) body:vec4f, @location(4) spots:vec4f, @location(5) tail:vec4f, @location(6) mouth:vec4f)->FlameOut {
    // Two triangles for each side of a box, seen from outside counter-clockwise.
    let side=i/6u;
    let axis=side%3u;
    let out=select(-1.,1.,side<3u);
    var uv=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(1.,1.),vec2f(-1.,-1.),vec2f(1.,1.),vec2f(-1.,1.))[i%6u];
    if out<0. { uv=uv.yx; }
    var c=vec3f(out,uv);
    if axis==1u { c=vec3f(uv.y,out,uv.x); }
    if axis==2u { c=vec3f(uv,out); }
    let spreads=flame_spreads(form.x,body.w);
    let wide=max(1.35*max(at.w,1.9*way.w),2.*spreads+way.w);
    // A little into the ground, which is not quite level.
    let long=select(form.x,min(form.x,body.w+0.3*spreads+1.),spreads>0.);
    let up=normalize(select(vec3f(1.,0.,0.),vec3f(0.,1.,0.),abs(way.x)>0.7));
    let a=normalize(cross(way.xyz,up));
    let b=cross(way.xyz,a);
    let p=at.xyz+way.xyz*(0.5*long*(1.+c.x))+(a*c.y+b*c.z)*(0.5*wide*1.05);
    return FlameOut(frame.view_proj*vec4f(p,1.),p,at,way,form,body,spots,tail,mouth);
}
@fragment fn flame_fs(f:FlameOut)->@location(0) vec4f {
    let eye=frame.eye.xyz;
    let ray=normalize(f.p-eye);
    let far=distance(f.p,eye);
    let uv=f.clip.xy*frame.viewport.zw;
    let solid=distance(unproject(uv,max(1e-7,textureLoad(behind_z,vec2i(f.clip.xy),0))),eye);
    // Along the axis and around it.
    let start=eye-f.at.xyz;
    let s0=dot(start,f.way.xyz);
    let ds=dot(ray,f.way.xyz);
    let q0=start-f.way.xyz*s0;
    let dq=ray-f.way.xyz*ds;
    let length=f.form.x;
    let spreads=flame_spreads(length,f.body.w);
    let long=select(length,f.body.w,spreads>0.);
    // One offset for each pixel, always the same.
    let jitter=pixel_dice(f.clip.xy);
    var sum=vec3f(0.);
    if spreads>0. { sum=flame_sheet(f,q0,dq,s0,ds,eye,ray,solid,jitter); }
    let wide=0.68*max(f.at.w,1.9*f.way.w);
    // Where the ray is inside a round bar, and between its ends.
    let a=max(dot(dq,dq),1e-7);
    let b=dot(q0,dq);
    let root=b*b-a*(dot(q0,q0)-wide*wide);
    if root<=0. { return vec4f(sum*FLAME_LIGHT,0.); }
    var t0=max(0.,(-b-sqrt(root))/a);
    var t1=min(min(far,solid),(-b+sqrt(root))/a);
    let ends=(vec2f(0.,long)-s0)/select(ds,1e-6,abs(ds)<1e-6);
    t0=max(t0,min(ends.x,ends.y));
    t1=min(t1,max(ends.x,ends.y));
    if t1<=t0 { return vec4f(sum*FLAME_LIGHT,0.); }
    const STEPS=36;
    // Everything is as fine as it is far from the nozzle, so the steps are too. Even
    // ones would miss the nozzle of a jet that is a hundred times as wide.
    let near=clamp(-dot(start,ray),t0,t1);
    let gap=max(0.5*f.at.w,length3(start+ray*near));
    let u0=asinh((t0-near)/gap);
    let du=(asinh((t1-near)/gap)-u0)/f32(STEPS);
    var clear=1.;
    for(var i=0;i<STEPS;i++) {
        let u=u0+du*(f32(i)+jitter);
        let t=near+gap*sinh(u);
        let dt=gap*cosh(u)*du;
        // As much of it as comes through dust and mist before it.
        if i%4==0 { clear=haze_before(eye+ray*t).a; }
        let r=length3(q0+dq*t);
        // A shock bends back from its middle.
        let s=s0+ds*t-select(0.,r*r/(2.*f.mouth.w),f.mouth.w>0.);
        if s<0. { continue; }
        let x=s/length;
        var reach=flame_reach(f.form,f.at.w,f.way.w,s);
        // At the nozzle it is still as hot and dense as it leaves. That goes as it
        // widens to the pressure outside, which takes longer the thinner the air is.
        let open=flame_opens(f.form,f.at.w,f.way.w,s);
        let thin=min(1.,0.5*f.at.w/max(open,1e-3));
        let dense=thin*thin*thin*exp(-2.*(r*r)/max(open*open,1e-6))*(1.-smoothstep(0.35,1.,x));
        var light=f.mouth.rgb*(dense/f.at.w);
        // Eddies grow on its edge and travel along with the gas.
        let along=vec3f(q0+dq*t)+f.way.xyz*(s-frame.settings.z*60.);
        let wave=textureSampleLevel(noise_volume,pack_sampler,(along/(0.6*f.way.w)+vec3f(17.*f.spots.w))*(1./32.),0.).w;
        reach*=1.+0.16*wave*smoothstep(0.03,0.4,x);
        // Bulges between its shocks, as strong as the pressures differ.
        var bright=0.;
        if f.form.z>0. {
            var node=0.;
            var cell=f.form.z;
            for(var k=0;k<FLAME_CELLS;k++) {
                let u=(s-node)/cell;
                let fade=1.-f32(k)/f32(FLAME_CELLS);
                if u>=0. && u<1. {
                    let swell=sin(3.14159265*u);
                    reach*=1.+clamp(0.3*f.form.w,-0.22,0.3)*fade*swell*swell;
                }
                // Hot again right behind the shock at the end of a cell.
                let d=(s-node-cell)/(0.2*cell);
                bright+=fade*exp(-d*d-9.*r*r/(f.way.w*f.way.w));
                node+=cell;
                cell*=0.955;
            }
            bright*=clamp(abs(f.form.w)*1.6,0.,1.);
        }
        let y=r/max(reach,1e-3);
        let core=(1.-smoothstep(0.35,1.05,y))*(1.-smoothstep(0.35,1.,x));
        // What is left of the fuel burns where it meets the air.
        let rim=exp(-pow((y-0.78)/0.26,2.))*smoothstep(0.02,0.3,x)*(1.-smoothstep(0.55,1.,x));
        let late=(1.-smoothstep(0.2,1.,y))*smoothstep(0.25,0.7,x)*(1.-smoothstep(0.75,1.,x));
        light+=(f.body.rgb*core+f.spots.rgb*bright*2.)/f.way.w+f.tail.rgb*(rim+late)/(1.5*f.way.w);
        sum+=light*(dt*clear);
    }
    return vec4f(sum*FLAME_LIGHT*transmission(ray*t0),0.);
}
/// What the ground turns outwards runs on along that as a thin sheet and burns there.
fn flame_sheet(f:FlameOut, q0:vec3f, dq:vec3f, s0:f32, ds:f32, eye:vec3f, ray:vec3f, solid:f32, jitter:f32)->vec3f {
    let ground=f.body.w;
    let half=max(flame_reach(f.form,f.at.w,f.way.w,ground),1e-2);
    let spreads=flame_spreads(f.form.x,ground);
    // Between the ground and what is over the thickest of it, and within its rim.
    let top=1.5*(0.5*half+0.09*spreads);
    let over=(ground-s0-vec2f(0.,top))/select(ds,1e-6,abs(ds)<1e-6);
    let a=max(dot(dq,dq),1e-7);
    let b=dot(q0,dq);
    let root=b*b-a*(dot(q0,q0)-(spreads+half)*(spreads+half));
    if root<=0. { return vec3f(0.); }
    let t0=max(max(0.,(-b-sqrt(root))/a),min(over.x,over.y));
    let t1=min(min(solid,(-b+sqrt(root))/a),max(over.x,over.y));
    if t1<=t0 { return vec3f(0.); }
    const STEPS=20;
    let dt=(t1-t0)/f32(STEPS);
    var sum=vec3f(0.);
    var clear=1.;
    for(var i=0;i<STEPS;i++) {
        let t=t0+dt*(f32(i)+jitter);
        if i%4==0 { clear=haze_before(eye+ray*t).a; }
        let q=q0+dq*t;
        let r=max(length3(q),1e-3);
        let high=max(ground-s0-ds*t,0.);
        // Eddies roll outwards on it.
        let along=q/r*6.+f.way.xyz*((r-frame.settings.z*40.+high)/(0.6*f.way.w));
        let wave=textureSampleLevel(noise_volume,pack_sampler,(along+vec3f(17.*f.spots.w))*(1./32.),0.).w;
        // As much gas as comes down passes each ring. It takes in air from above.
        let thick=(0.5*half*half/max(r,half)+0.09*max(r-half,0.))*(1.+0.35*wave);
        let x=(ground+1.5*max(r-half,0.))/f.form.x;
        let burns=smoothstep(0.02,0.3,x)*(1.-smoothstep(0.55,1.,x))+smoothstep(0.25,0.7,x)*(1.-smoothstep(0.75,1.,x));
        sum+=f.tail.rgb*(burns*(1.-smoothstep(0.4,1.4,high/thick))*smoothstep(0.5,1.,r/half)*clear);
    }
    return sum*(dt/(1.5*f.way.w))*transmission(ray*t0);
}
fn length3(v:vec3f)->f32 { return sqrt(dot(v,v)); }
