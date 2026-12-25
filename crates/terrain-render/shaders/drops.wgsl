// What rain does where it lands: rings on water, and crowns on ground that is hard or
// wet. Both come out of nets of cells that stand in the world, as many as drops fall
// there, see `falls.rs`. What is finer than a pixel makes water rough.

fn fall_dice(id:u32)->vec3f {
    var v=vec3u(id,id^0x9e3779b9u,id*0x85ebca6bu)*1664525u+1013904223u;
    v.x+=v.y*v.z; v.y+=v.z*v.x; v.z+=v.x*v.y;
    v^=v>>vec3u(16u);
    v.x+=v.y*v.z; v.y+=v.z*v.x; v.z+=v.x*v.y;
    return vec3f(v>>vec3u(8u))/16777216.;
}
/// Whether a roof keeps off what falls to a point at some speed: `Falling::misses` in
/// terrain says the same for the ground.
fn fall_misses(p:vec3f, speed:f32)->bool {
    let wind=vec2f(frame.falls[7].w,frame.falls[8].w);
    let back=-wind/max(speed,length(wind));
    for(var i=0;i<6;i+=3) {
        let off=p-frame.roofs[i].xyz;
        if frame.roofs[i].w==0. || dot(off,off)>100. { continue; }
        let turn=frame.roofs[i+2];
        let half=frame.roofs[i+1].xyz;
        let at=rotate_frame(off,turn);
        let way=rotate_frame(vec3f(back.x,1.,back.y),turn);
        let go=select(way,vec3f(1e-6),abs(way)<vec3f(1e-6));
        let a=(-half-at)/go;
        let b=(half-at)/go;
        let enters=min(a,b);
        let leaves=max(a,b);
        if max(max(enters.x,enters.y),max(enters.z,0.))<=min(leaves.x,min(leaves.y,leaves.z)) { return true; }
    }
    return false;
}
/// Drops wider than 1.6 mm that hit a level m2 in a second. Smaller ones leave no mark.
fn drops_land()->f32 {
    return frame.falls[7].y*frame.falls[1].w+frame.falls[7].z*frame.falls[2].w;
}
/// The light of a drop, which shows the sky and the ground upside down, half of each,
/// and spreads the sun to all sides.
fn drops_light()->vec3f {
    return (frame.ambient.rgb+ground_flux())*0.159+frame.insolation.rgb*(frame.sun.w*frame.deck[7].y*0.08);
}
/// Width of a cell of the nets, a 48th of the 9 m after which `fine` repeats.
const DROPS_CELL=0.1875;
/// One of the drops that hit a cell, one after the other: where, how much of its time is
/// over, and below 1 if it is there, as `odds` have it.
fn drop_lands(cell:vec2f, layer:u32, seconds:f32, odds:f32)->vec4f {
    let c=vec2u((vec2i(cell)%48+48)%48);
    let id=c.x+48u*c.y+2304u*layer;
    let t=frame.settings.z/seconds+fall_dice(id).x;
    let d=fall_dice(id+(u32(t)<<15u));
    return vec4f((cell+d.xy)*DROPS_CELL,fract(t),d.z/odds);
}
/// Share of a pixel that is dark with drops. Each one leaves a round spot a finger wide.
/// Then they meet, and draw together to one dark face.
fn drops_spot(p:vec3f, pixel:f32)->f32 {
    let share=frame.weather[2].w;
    // Whole cells per 9 m, see `fine`.
    const CELLS=720;
    let seen=smoothstep(0.7,2.,9./f32(CELLS)/pixel)*(1.-smoothstep(0.8,0.95,share));
    if share<0.002 || seen<=0. { return share; }
    // Circles that lie as chance has it cover 1-exp(-area): first more of them come, and
    // then they grow.
    let area=-log(1.-share);
    let there=min(1.,area/0.6);
    let wide=sqrt(area/(3.1416*there));
    let q=fine(p).xz*(f32(CELLS)/9.);
    let base=floor(q);
    let soft=pixel*(f32(CELLS)/9.);
    var dry=1.;
    for(var k=0;k<9;k++) {
        let cell=base+vec2f(f32(k%3-1),f32(k/3-1));
        let c=vec2u((vec2i(cell)%CELLS+CELLS)%CELLS);
        let d=fall_dice(c.x+4096u*c.y+0x40000000u);
        if d.z>there { continue; }
        // Wider and narrower ones, with the same area on average.
        let r=wide*(0.7+0.57*fract(17.*d.z));
        dry*=smoothstep(r-0.5*soft-0.08,r+0.5*soft+0.08,length(q-cell-d.xy));
    }
    return mix(share,1.-dry,seen);
}
/// How full the pores on top are while it rains: so full that as much sinks as falls,
/// K(S) = Ks S^p (Brooks and Corey), by the numbers of `pores.rs` in terrain-soil. After
/// rain that is as much as they hold against their weight, when 1 mm sinks in a day.
/// Traffic shuts the pores: 1 to 3 mm sink into a gravel road in an hour (Elliot and
/// others 2023), whatever it is made of.
fn rain_fills(mineral:vec4f, packed:f32)->f32 {
    // Logarithm of Ks in mm/h, and p.
    const SINKS=vec4f(10.49,4.77,1.22,-1.2);
    const POWER=vec4f(3.8,4.19,6.57,11.7);
    let open=dot(mineral,SINKS);
    let sinks=mix(open,min(open,0.7),smoothstep(0.2,0.7,packed));
    return exp(min(0.,log(max(frame.falls[11].y,0.04))-sinks)/dot(mineral,POWER));
}
/// How much of a pixel of level ground is behind the droplets that drops throw up where
/// they burst. The ground is all that knows of them, and shows them where the ray to it
/// passes them.
fn drops_burst(p:vec3f, view:vec3f, range:f32)->f32 {
    let rate=drops_land();
    let pixel=range*frame.falls[6].w;
    let seen=1.-smoothstep(0.006,0.016,pixel);
    if rate<=0. || seen<=0. || fall_misses(p-frame.eye.xyz,frame.falls[2].w) { return 0.; }
    // They go 1 cm up and 2 cm out, by assumption, and are down again after this time.
    const SECONDS=0.09;
    const LAYERS=3;
    const EACH=5;
    const HIGH=0.01;
    const OUT=0.02;
    // Half of the width of one, m.
    const SIZE=0.0008;
    let flat=max(length(view.xz),1e-3);
    let toward=view.xz/flat;
    let climbs=max(view.y,0.12)/flat;
    let q=fine(p).xz;
    let base=floor((q+toward*(0.5*HIGH/climbs))/DROPS_CELL-0.5);
    let odds=rate*DROPS_CELL*DROPS_CELL*SECONDS/f32(LAYERS);
    // Never finer than a pixel, but fainter then.
    let size=max(SIZE,0.6*pixel);
    let shows=0.7*(SIZE*SIZE)/(size*size);
    let near=OUT+size;
    var clear=1.;
    for(var layer=0;layer<LAYERS;layer++) { for(var k=0;k<4;k++) {
        let drop=drop_lands(base+vec2f(f32(k&1),f32(k>>1u)),u32(layer)+8u,SECONDS,odds);
        if drop.w>=1. { continue; }
        let off=drop.xy-q;
        // Where the ray to this pixel passes above the place that the drop hit.
        let aside=dot(off,vec2f(-toward.y,toward.x));
        let high=dot(off,toward)*climbs;
        if abs(aside)>near || high<-near*climbs-size || high>HIGH*1.3+near*climbs+size { continue; }
        for(var i=0;i<EACH;i++) {
            let one=fract(vec2f(0.618,0.755)*f32(i)+7.*drop.w);
            let turn=6.2832*(f32(i)/f32(EACH)+drop.w);
            let far=OUT*(0.4+0.6*one.x)*drop.z;
            let up=4.*HIGH*(0.6+0.7*one.y)*drop.z*(1.-drop.z);
            let miss=vec2f(aside+far*cos(turn),high-up-far*sin(turn)*climbs);
            clear*=1.-shows*(1.-smoothstep(0.5*size,1.5*size,length(miss)));
        }
    } }
    return (1.-clear)*seen;
}
