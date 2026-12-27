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
    @location(8) @interpolate(flat) last_at:vec4f,
    @location(9) @interpolate(flat) last_way:vec4f,
}
/// Light of the sun for the picture over what it brings in W/m², which a flame
/// counts in too: 172, 149 and 164 in its bands of red, green and blue.
const FLAME_LIGHT=vec3f(0.0259,0.0266,0.0234);
/// W/(m² sr) that nobody sees.
const FLAME_DARK=1e-3;
/// Light in the exposed picture from which on a flame gains ever less: with four times as
/// much it ends up nearly twice as bright. So the hue of the gas and the shapes within it
/// stay apart, where all of it would turn white.
const FLAME_BRIGHT=0.9;
/// Shock cells that can be seen, and how much shorter each is than the one before.
const FLAME_CELLS=7.;
const FLAME_SHRINKS=0.955;
/// Eddies that pass a place in a second, about 0.3 in each of 60 frames. The gas is far
/// faster, but then the eye finds no two frames alike and sees only flicker.
const FLAME_FLOWS=18.;
/// Times in a second that a pattern of eddies gives way to a new one.
const FLAME_RENEWS=3.;

/// How the edge of a jet runs.
struct FlameEdge {
    exit:f32,   // half the width at the nozzle, m
    more:f32,   // what that gains until it has the pressure outside, m
    bend:f32,   // how soon, 1/m
    length:f32, // where the last of it stops to glow, m
}
fn flame_edge(at:vec4f, way:vec4f, form:vec4f)->FlameEdge {
    let more=0.5*(way.w-at.w);
    return FlameEdge(0.5*at.w,more,abs(tan(clamp(form.y,-0.5,1.1)))/max(abs(more),1e-3),form.x);
}
/// Half the width of the gas a way along it. At the nozzle its edge turns by `form.y`,
/// and from there it tends to the width that it has with the pressure outside.
fn flame_opens(e:FlameEdge, s:f32)->f32 { return e.exit+e.more*(1.-exp(-s*e.bend)); }
/// What the air that it drags in adds to that, at a share of its length. Its hot part
/// ends in a tip.
fn flame_mixes(x:f32)->f32 { return (1.+1.15*x)*sqrt(max(0.,1.-x*x*x)); }
/// Two directions square to `way` and to each other, always the same ones for it.
fn flame_sides(way:vec3f)->mat2x3f {
    let up=select(vec3f(1.,0.,0.),vec3f(0.,1.,0.),abs(way.x)>0.7);
    let a=normalize(cross(way,up));
    return mat2x3f(a,cross(way,a));
}
/// What the ground makes of a jet that meets it: a sheet that runs outwards and burns.
struct FlameGround {
    hit:vec3f,   // where the axis meets it
    up:vec3f,
    half:f32,    // half the width of the jet there, m
    spreads:f32, // how far the sheet goes on until it has burned, m, or 0 without one
    rim:f32,     // farthest that a tongue of it gets, and highest, m
    top:f32,
}
fn flame_ground(e:FlameEdge, at:vec3f, way:vec3f, ground:f32)->FlameGround {
    // A sheet takes in more air for each metre than a jet; beyond this radius it has
    // cooled into glowing dust and steam.
    let spreads=select(0.,(e.length-ground)*0.48,ground>0.&&ground<e.length);
    let half=max(flame_opens(e,ground)*flame_mixes(clamp(ground/e.length,0.,1.)),1e-2);
    // Ground is level, however the jet leans.
    let up=select(-way,vec3f(0.,1.,0.),way.y<-0.5);
    return FlameGround(at+way*ground,up,half,spreads,1.55*(spreads+half),1.3*half+0.44*spreads);
}
@vertex fn flame_vs(@builtin(vertex_index) i:u32, @location(0) at:vec4f, @location(1) way:vec4f,
    @location(2) form:vec4f, @location(3) body:vec4f, @location(4) spots:vec4f, @location(5) tail:vec4f, @location(6) mouth:vec4f, @location(7) last_at:vec4f, @location(8) last_way:vec4f)->FlameOut {
    // Two triangles for each side of a box, seen from outside counter-clockwise.
    let side=i/6u;
    let axis=side%3u;
    let out=select(-1.,1.,side<3u);
    var uv=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(1.,1.),vec2f(-1.,-1.),vec2f(1.,1.),vec2f(-1.,1.))[i%6u];
    if out<0. { uv=uv.yx; }
    var c=vec3f(out,uv);
    if axis==1u { c=vec3f(uv.y,out,uv.x); }
    if axis==2u { c=vec3f(uv,out); }
    let wide=0.72*max(at.w,1.9*way.w);
    var down=way.xyz;
    var middle=at.xyz;
    var ends=vec2f(0.,form.x);
    var around=wide;
    let g=flame_ground(flame_edge(at,way,form),at.xyz,way.xyz,body.w);
    if g.spreads>0. {
        // Around the sheet, and around the jet that leans over it. The nozzle may be lower
        // than the flames get. A little into the ground, which is not quite level.
        down=-g.up;
        middle=g.hit;
        let above=body.w*dot(way.xyz,down);
        let aside=sqrt(max(0.,body.w*body.w-above*above));
        ends=vec2f(-max(g.top,above+select(0.,wide,aside>0.)),1.+0.3*g.spreads);
        around=max(g.rim,aside+wide);
    }
    let sides=flame_sides(down);
    let p=middle+down*mix(ends.x,ends.y,0.5+0.5*c.x)+sides*(c.yz*around);
    return FlameOut(frame.view_proj*vec4f(p,1.),p,at,way,form,body,spots,tail,mouth,last_at,last_way);
}
/// Eddies that go along the third axis of their pattern. Two layers of it move at once.
/// Each starts over while only the other shows, so neither gets far from where it was
/// laid, and no pattern slides when the jet turns or widens.
struct FlameFlow { first:vec4f, second:vec4f, shares:vec2f }
fn flame_flow(seed:f32)->FlameFlow {
    let pace=max(frame.picture.flames_eddy_speed,0.1);
    let beat=frame.settings.z*FLAME_RENEWS*pace+seed;
    let own=32.*fract(seed*vec3f(13.7,7.3,5.1));
    let a=floor(beat);
    let b=floor(beat+0.5);
    let p=vec2f(beat-a,beat+0.5-b);
    let share=abs(2.*p.x-1.);
    // A new place in the pattern each time, or it would be seen to repeat.
    let first=own+32.*fract(a*vec3f(0.618,0.382,0.27));
    let second=own+32.*fract(b*vec3f(0.382,0.618,0.73)+0.5);
    let gone=(p-0.5)*(FLAME_FLOWS/FLAME_RENEWS);
    // Both together vary as much as one alone.
    return FlameFlow(vec4f(first-vec3f(0.,0.,gone.x),p.x-0.5),vec4f(second-vec3f(0.,0.,gone.y),p.y-0.5),
        vec2f(1.-share,share)*inverseSqrt(1.-2.*share*(1.-share)));
}
/// About 0, with a deviation of 1. `at` counts in eddies. They also move out from the axis.
fn flame_eddies(flow:FlameFlow, at:vec3f)->f32 {
    let a=vec3f(at.xy*(1.-0.25*flow.first.w),at.z)+flow.first.xyz;
    let b=vec3f(at.xy*(1.-0.25*flow.second.w),at.z)+flow.second.xyz;
    return dot(flow.shares,vec2f(textureSampleLevel(noise_volume,pack_sampler,a*(1./32.),0.).w,
        textureSampleLevel(noise_volume,pack_sampler,b*(1./32.),0.).w));
}
/// Light of a flame as the picture gets it, and how much it hides of what is behind it.
/// Thin gas only adds its light. The brighter it is, the less more of it adds, in every
/// colour alike, so that it keeps its hue. Bright ones hide part of each other, so that
/// many jets one behind the other end up little brighter than one.
fn flame_shown(sum:vec3f)->vec4f {
    let light=max(sum,vec3f(0.))*FLAME_LIGHT*max(frame.picture.flames_brightness,0.);
    let deep=max(light.r,max(light.g,light.b))*frame.insolation.w/FLAME_BRIGHT;
    return vec4f(light*pow(1.+deep,-0.55),0.75*(1.-exp(-0.3*deep)));
}
fn flame_most(light:vec3f)->f32 { return max(light.r,max(light.g,light.b)); }
@fragment fn flame_fs(f:FlameOut)->@location(0) vec4f {return flame_colour(f);}
/// A volume has no single depth. Track its visible core in nozzle coordinates.
@fragment fn flame_motion_fs(f:FlameOut)->@location(0) vec2f {
    if flame_colour(f).a<0.1 {discard;}
    if f.last_at.w<=0. {return vec2f(MOTION_UNKNOWN);}
    let ray=normalize(f.p-frame.eye.xyz);
    let to=f.at.xyz-frame.eye.xyz;
    let c=dot(f.way.xyz,ray);
    let along=clamp((c*dot(to,ray)-dot(to,f.way.xyz))/max(1e-6,1.-c*c),0.,f.form.x);
    let on=to+along*f.way.xyz;
    let offset=transpose(flame_sides(f.way.xyz))*(ray*dot(ray,on)-on);
    let was=f.last_at.xyz+f.last_way.xyz*(along/f.form.x*f.last_at.w)
        +flame_sides(f.last_way.xyz)*offset*(f.last_way.w/f.way.w);
    return motion_px(f.clip.xy,was,true);
}
fn flame_colour(f:FlameOut)->vec4f {
    let eye=frame.eye.xyz;
    let ray=normalize(f.p-eye);
    let uv=f.clip.xy*frame.viewport.zw;
    let solid=min(distance(f.p,eye),distance(unproject(uv,max(1e-7,textureLoad(behind_z,vec2i(f.clip.xy),0))),eye));
    // One offset for each pixel and jet, always the same.
    let jitter=fract(pixel_dice(f.clip.xy)+f.spots.w);
    let edge=flame_edge(f.at,f.way,f.form);
    let ground=flame_ground(edge,f.at.xyz,f.way.xyz,f.body.w);
    let flow=flame_flow(f.spots.w);
    var sum=flame_jet(f,edge,ground,flow,ray,uv,solid,jitter);
    if ground.spreads>0. && max(flame_most(f.tail.rgb),flame_most(f.body.rgb))>FLAME_DARK {
        sum+=flame_sheet(f,ground,flow,ray,uv,solid,jitter);
    }
    return flame_shown(sum);
}
/// Light of the spots behind the shocks at a way `s` along the jet and `r` from its axis,
/// where it is `open` wide to one side, and in y how much it bulges there.
fn flame_shocks(f:FlameOut, s:f32, r:f32, open:f32)->vec2f {
    let past=1.-s*(1.-FLAME_SHRINKS)/f.form.z;
    if past<=pow(FLAME_SHRINKS,FLAME_CELLS) { return vec2f(0.); }
    let k=floor(log(past)/log(FLAME_SHRINKS));
    let cell=f.form.z*pow(FLAME_SHRINKS,k);
    let u=clamp((s-(f.form.z-cell)/(1.-FLAME_SHRINKS))/cell,0.,1.);
    let swell=sin(3.14159265*u);
    let bulge=clamp(0.3*f.form.w,-0.22,0.3)*(1.-k/FLAME_CELLS)*swell*swell;
    if r>0.85*open*(1.+bulge) { return vec2f(0.,bulge); }
    // Air that pinches the jet makes its shocks cross at the waist. In a jet that bulges
    // they cross where it is back at its first width.
    var d=u-select(0.92,0.5,f.form.w<0.);
    var n=k;
    if d<-0.5 { d+=1.; n-=1.; }
    if n<0. { return vec2f(0.,bulge); }
    let y=r/open;
    // It lights up at once and dies down along the way: a short cone, then a long one.
    let m=abs(d)/select(0.13,0.3,d>0.)+y/0.5;
    let spot=(1.-smoothstep(0.45,1.,m))*(0.6+0.8*max(0.,1.-m));
    // The slanted shocks that cross there, fainter towards the edge.
    let slant=(y-2.1*abs(d))/0.09;
    let far=1.-4.*d*d;
    let flanks=0.16*exp(-slant*slant)*far*far;
    return vec2f((spot+flanks)*(1.-n/FLAME_CELLS),bulge);
}
/// W/(m² sr) of the jet itself.
fn flame_jet(f:FlameOut, edge:FlameEdge, ground:FlameGround, flow:FlameFlow, ray:vec3f, uv:vec2f, solid:f32, jitter:f32)->vec3f {
    // Along the axis and around it.
    let start=frame.eye.xyz-f.at.xyz;
    let s0=dot(start,f.way.xyz);
    let ds=dot(ray,f.way.xyz);
    let q0=start-f.way.xyz*s0;
    let dq=ray-f.way.xyz*ds;
    let wide=0.68*max(f.at.w,1.9*f.way.w);
    // One that leans gets farther on one side until it meets the ground.
    let leans=sqrt(max(0.,1.-f.way.y*f.way.y))/max(abs(f.way.y),0.5);
    let long=select(edge.length,min(edge.length,f.body.w+wide*leans),ground.spreads>0.);
    // Where the ray is inside a round bar, and between its ends.
    let a=max(dot(dq,dq),1e-7);
    let b=dot(q0,dq);
    let root=b*b-a*(dot(q0,q0)-wide*wide);
    if root<=0. { return vec3f(0.); }
    let ends=(vec2f(0.,long)-s0)/select(ds,1e-6,abs(ds)<1e-6);
    let t0=max(max(0.,(-b-sqrt(root))/a),min(ends.x,ends.y));
    let t1=min(min(solid,(-b+sqrt(root))/a),max(ends.x,ends.y));
    if t1<=t0 { return vec3f(0.); }
    let shocks=f.form.z>0. && flame_most(f.spots.rgb)>FLAME_DARK;
    let burns=flame_most(f.tail.rgb)>FLAME_DARK;
    let glows=burns || shocks || flame_most(f.body.rgb)>FLAME_DARK;
    // With nothing to hold it, gas fans out and thins, and ends before its first shock.
    // It turns into a jet bit by bit as the air gets thicker.
    let fan=smoothstep(0.15,0.35,f.form.y)*select(smoothstep(0.4,1.,f.form.z/edge.length),1.,f.form.z<=0.);
    let strong=clamp(abs(f.form.w)*1.6,0.,1.);
    let widest=max(f.at.w,f.way.w);
    // Everything is as fine as it is far from the nozzle, so the steps are too. Even
    // ones would miss the nozzle of a jet that is a hundred times as wide.
    const STEPS=36;
    let near=clamp(-dot(start,ray),t0,t1);
    let gap=max(0.5*f.at.w,length3(start+ray*near));
    let u0=asinh((t0-near)/gap);
    let du=(asinh((t1-near)/gap)-u0)/f32(STEPS);
    let sides=flame_sides(f.way.xyz);
    let w0=(frame.view_proj*vec4f(frame.eye.xyz,1.)).w;
    let dw=(frame.view_proj*vec4f(ray,0.)).w;
    var sum=vec3f(0.);
    var clear=1.;
    for(var i=0;i<STEPS;i++) {
        let v=u0+du*(f32(i)+jitter);
        let t=near+gap*sinh(v);
        // As much of it as comes through dust and mist before it.
        if i%4==0 {
            clear=haze_until(uv,w0+dw*t).a;
            if clear<1e-3 { break; }
        }
        let q=q0+dq*t;
        let r=length3(q);
        // A shock bends back from its middle.
        let s=s0+ds*t-select(0.,r*r/(2.*f.mouth.w),f.mouth.w>0.);
        if s<0. || s>edge.length { continue; }
        let x=s/edge.length;
        let open=max(flame_opens(edge,s),1e-3);
        // At the nozzle it is still as hot and dense as it leaves. That goes as it widens to
        // the pressure outside, which takes longer the thinner the air is. The same gas
        // passes every width, so it thins with the square of that.
        let thin=min(1.,edge.exit/open);
        let round=exp(-2.*r*r/(open*open));
        let fades=1.-smoothstep(0.25,1.,x);
        var light=f.mouth.rgb*(thin*thin*round*exp(-s/(3.*widest))*fades/f.at.w);
        light+=f.body.rgb*(fan*thin*round*fades/(1.25*open));
        if glows && fan<1. {
            var reach=open*flame_mixes(x);
            // Nothing is out here, however its eddies and shocks bulge.
            if r<1.7*reach {
                // Eddies grow on its edge and with the way that they have gone.
                let grown=1.+s/(12.*f.way.w);
                let size=0.6*f.way.w*grown;
                let eddy=vec3f((q*sides)/size,15.*log(grown));
                var wave=flame_eddies(flow,eddy);
                // Its edge is torn into finer ones.
                if r>0.4*reach { wave=0.85*wave+0.55*smoothstep(0.4,0.7,r/reach)*flame_eddies(flow,2.3*eddy+5.); }
                let loose=smoothstep(0.03,0.5,x)*max(frame.picture.flames_turbulence,0.);
                reach*=1.+clamp((0.1+0.1*x)*wave,-0.35,0.35)*loose;
                if shocks {
                    let shock=flame_shocks(f,s,r,open);
                    reach*=1.+shock.y;
                    light+=f.spots.rgb*((1.-fan)*shock.x*strong*max(frame.picture.flames_shock_diamonds,0.)*(1.-smoothstep(0.5,0.9,x))*4./f.way.w);
                }
                // The flat shock, and the hot gas right behind it.
                let d=(s-f.tail.w)/f.way.w;
                if f.tail.w>0. && abs(d)<0.6 {
                    let plate=exp(-d*d/select(0.0018,0.05,d>0.))*(1.-smoothstep(0.26,0.4,r/open));
                    light+=f.spots.rgb*((1.-fan)*plate*max(frame.picture.flames_shock_diamonds,0.)*4./f.way.w);
                }
                let y=r/max(reach,1e-3);
                let licks=clamp(1.+0.6*wave*loose,0.1,2.6);
                let core=(1.-smoothstep(0.35,1.05,y))*(1.-smoothstep(0.3,0.9,x))*(1.+0.2*(licks-1.));
                // What is left of the fuel burns where it meets the air.
                let dr=(y-0.78)/0.26;
                let rim=exp(-dr*dr)*smoothstep(0.03,0.35,x)*(1.-smoothstep(0.55,1.,x));
                let late=(1.-smoothstep(0.2,1.,y))*smoothstep(0.25,0.7,x)*(1.-smoothstep(0.7,1.,x));
                light+=(f.body.rgb*core+f.tail.rgb*((rim+late)*licks/1.5))*((1.-fan)/f.way.w);
            }
        }
        sum+=light*(gap*cosh(v)*du*clear);
    }
    return sum*transmission(ray*t0);
}
/// How thick the sheet is at `r` from its middle, by how much it curls up off the ground,
/// and the ceiling over which nothing of it rises. Near the impact point it runs flat and
/// thin along the plate; farther out it slows, thickens, and rolls up into a turbulent rim.
fn flame_height(g:FlameGround, r:f32)->vec3f {
    let gone=max(r-g.half,0.);
    let share=gone/max(g.spreads,1e-3);
    let thick=0.35*g.half*g.half/max(r,g.half)+0.095*gone+0.06*g.spreads*smoothstep(0.35,0.95,share);
    let lifts=0.11*g.spreads*smoothstep(0.38,1.05,share)*smoothstep(0.38,1.05,share);
    return vec3f(thick,lifts,2.0*lifts+3.0*thick);
}
/// 3D Cartesian billows advected radially outward along `dir` and curled upward across the
/// two crossfading flow layers, avoiding polar spoke stretching.
fn flame_sheet_billow(flow:FlameFlow, u:vec3f, dir:vec2f, scale:f32, speed:f32, lift:f32, off:vec3f)->f32 {
    let inv=1./max(scale,0.15);
    let vel=vec3f(dir*speed,lift);
    let a=(u-vel*flow.first.w)*inv+flow.first.xyz+off;
    let b=(u-vel*flow.second.w)*inv+flow.second.xyz+off;
    return dot(
        flow.shares,
        vec2f(
            textureSampleLevel(noise_volume,pack_sampler,a*(1./32.),0.).w,
            textureSampleLevel(noise_volume,pack_sampler,b*(1./32.),0.).w,
        ),
    );
}
/// W/(m² sr) of what the ground turns outwards: a thin, nearly transparent blue-white
/// supersonic wall jet near the core that breaks into multi-scale 3D turbulent billows,
/// curls upward at its slowing rim, and dissolves into the pad dust cloud.
fn flame_sheet(f:FlameOut, g:FlameGround, flow:FlameFlow, ray:vec3f, uv:vec2f, solid:f32, jitter:f32)->vec3f {
    let start=frame.eye.xyz-g.hit;
    let h0=dot(start,g.up);
    let dh=dot(ray,g.up);
    let q0=start-g.up*h0;
    let dq=ray-g.up*dh;
    // Between the ground, which is not quite level, and what is over the highest of it, and
    // within its rim.
    let over=(vec2f(-0.1*g.half,g.top)-h0)/select(dh,1e-6,abs(dh)<1e-6);
    let a=max(dot(dq,dq),1e-7);
    let b=dot(q0,dq);
    let root=b*b-a*(dot(q0,q0)-g.rim*g.rim);
    if root<=0. { return vec3f(0.); }
    var t0=max(max(0.,(-b-sqrt(root))/a),min(over.x,over.y));
    var t1=min(min(solid,(-b+sqrt(root))/a),max(over.x,over.y));
    if t1<=t0 { return vec3f(0.); }
    // A flat ray goes a long way over the low middle of it. Only the part with gas counts.
    const LOOKS=16;
    let look=(t1-t0)/f32(LOOKS);
    var enters=t1;
    var leaves=t0;
    var before=0.;
    for(var i=0;i<=LOOKS;i++) {
        let t=t0+look*f32(i);
        let over=h0+dh*t-flame_height(g,length3(q0+dq*t)).z;
        // Where it goes in or out between two looks.
        let cross=t-look*over/min(over-before,-1e-6);
        if over<0. { enters=min(enters,select(t,cross,i>0&&before>0.)); leaves=t; }
        else if before<0. { leaves=t-look*over/max(over-before,1e-6); }
        before=over;
    }
    t0=enters;
    t1=leaves;
    if t1<=t0 { return vec3f(0.); }
    // Enough steps to resolve the curling 3D billows without banding.
    let steps=i32(clamp((t1-t0)/(0.045*(g.spreads+g.half)),20.,44.));
    let dt=(t1-t0)/f32(steps);
    let sides=flame_sides(-g.up);
    let w0=(frame.view_proj*vec4f(frame.eye.xyz,1.)).w;
    let dw=(frame.view_proj*vec4f(ray,0.)).w;
    // Where the jet strikes the plate it stays as hot and blue-white as in the core.
    let gone=f.body.w/f.form.x;
    let fresh=1.-smoothstep(0.35,0.92,gone);
    let struck=(f.body.rgb+0.55*f.spots.rgb+f.mouth.rgb*(0.45*exp(-f.body.w/(3.*max(f.at.w,f.way.w)))))
        *fresh/f.way.w;
    let turb=max(frame.picture.flames_turbulence,0.);
    // Three widely separated 3D billow scales (large rolling lobes, medium swirls, fine wisps).
    let scale_big=max(0.42*g.spreads,1.1*g.half);
    let scale_mid=max(0.16*g.spreads,0.45*g.half);
    let scale_fine=max(0.06*g.spreads,0.2*g.half);
    let seed_off=32.*fract(f.spots.w*vec3f(3.7,5.3,9.1));
    var sum=vec3f(0.);
    var clear=1.;
    var through=1.;
    for(var i=0;i<steps;i++) {
        let t=t0+dt*(f32(i)+0.15+0.7*jitter);
        if i%4==0 { clear=haze_until(uv,w0+dw*t).a; }
        if clear*through<1e-3 { break; }
        let q=q0+dq*t;
        let r=max(length3(q),1e-3);
        let high=max(h0+dh*t,0.);
        let share=max(r-g.half,0.)/max(g.spreads,1e-3);
        let height=flame_height(g,r);
        let thick=height.x;
        let lifts=height.y;
        if r>g.rim || high>height.z { continue; }
        let planar=q*sides;
        let dir=planar/r;
        let u=vec3f(planar,high);
        // Outward wall-jet flow slows with radius and rolls upward as the rim curls.
        let slow=1./(1.+1.1*share);
        let adv_speed=0.7*g.spreads*slow;
        let adv_lift=0.35*lifts;
        let big=flame_sheet_billow(flow,u,dir,scale_big,adv_speed,adv_lift,seed_off);
        let warp=u+vec3f(dir*(0.22*scale_big*big),0.15*scale_big*big);
        let mid=flame_sheet_billow(flow,warp,dir,scale_mid,1.25*adv_speed,1.3*adv_lift,seed_off+vec3f(7.1,13.3,5.9));
        let fine_w=min(1.,0.35*scale_fine/max(dt,1e-3));
        let fine=flame_sheet_billow(flow,warp,dir,scale_fine,1.5*adv_speed,1.5*adv_lift,seed_off+vec3f(17.3,3.7,11.9))*fine_w;
        let billow=(0.62*big+0.34*mid+0.18*fine)*smoothstep(0.35,1.8,r/g.half)*turb;
        // Large billows carve deep bays and unequal rolling lobes around the outer rim,
        // fading strictly to zero before the radial and vertical march bounds.
        let y=share/clamp(1.+0.48*big*turb+0.20*mid*turb,0.42,1.55);
        let rim_fade=(1.-smoothstep(0.32,0.96,y))*(1.-smoothstep(0.80*g.rim,0.98*g.rim,r));
        if rim_fade<=1e-3 { continue; }
        let curl_lift=lifts*clamp(1.+0.55*big*turb+0.22*mid*turb,0.2,1.85);
        let local_thick=thick*clamp(1.+0.42*billow,0.45,1.8);
        let h=(high-curl_lift)/max(local_thick,1e-2);
        let cap=min(height.z,g.top);
        let layer=max(0.,exp(-h*h*select(1.,0.35,h<0.))-0.03)*(1.-smoothstep(0.70*cap,0.98*cap,high));
        if layer<=1e-3 { continue; }
        // Clean blue-white impingement core & thin supersonic wall jet hugging the plate.
        let cr=(r/g.half-0.85)/0.75;
        let core_ring=exp(-cr*cr*select(1.,0.25,r<0.85*g.half));
        let sr=(r/g.half-2.0)/0.55;
        let shock_ring=0.45*exp(-sr*sr);
        let core_h=exp(-2.2*high*high/max(g.half*g.half,0.04));
        let wall_blue=(1.-smoothstep(0.08,0.78,y))*exp(-1.35*max(high,0.)/max(local_thick,0.05))
            *(0.55+0.45*smoothstep(-0.6,0.9,mid))*fresh;
        let blue_glow=struck*(core_ring*core_h+shock_ring*core_h+0.55*wall_blue);
        // Warm orange-amber belongs only to the turbulent folding outer rim and hot
        // entrained dust/steam, swallowed softly where pad dust thickens.
        let outer_zone=smoothstep(0.28,0.72,y)*rim_fade;
        let pb=smoothstep(-0.55,1.25,billow);
        let puff=0.14+1.65*pb*pb;
        let dust_veil=smoothstep(0.10,0.68,clear);
        let ember=mix(
            vec3f(1.,0.80,0.55),
            vec3f(1.,0.40,0.14),
            clamp(smoothstep(0.25,0.9,y)+0.22*max(h,0.)-0.2*mid,0.,1.),
        );
        let warm_glow=f.tail.rgb*ember*(outer_zone*layer*puff*dust_veil/(2.6*f.way.w));
        // Clean blue core is nearly transparent; soot/dust opacity rises only in the curling rim.
        let soot=max(layer*(0.05+0.36*outer_zone*rim_fade)/max(local_thick,0.05),1e-4);
        let passes=exp(-dt*soot);
        let within=(1.-passes)/soot;
        sum+=(blue_glow+warm_glow)*(within*clear*through);
        through*=passes;
    }
    return sum*transmission(ray*t0);
}
fn length3(v:vec3f)->f32 { return sqrt(dot(v,v)); }
