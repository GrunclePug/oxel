// The same pieces as the eye pass, binned over the nearby print tiles. A
// ray uses the real triangle floor even when it leaves the starting piece.
@group(3) @binding(1) var<storage,read> print_beds:array<vec4u>;

fn print_bed_post(c:PostCorner, at:vec2u)->vec3f {
    return post_of(PostCorner(at.x+17u*at.y,c.place,c.away,c.ids)).point.xyz;
}

/// Height and coverage of a triangle with possibly collapsed stitch vertices.
fn print_bed_face(p:vec2f,a:vec3f,b:vec3f,c:vec3f)->vec2f {
    let x=b.xz-a.xz;
    let z=c.xz-a.xz;
    let off=p-a.xz;
    let area=x.x*z.y-x.y*z.x;
    if abs(area)<1e-9 { return vec2f(0.); }
    let u=(off.x*z.y-off.y*z.x)/area;
    let v=(x.x*off.y-x.y*off.x)/area;
    if min(min(u,v),1.-u-v)<-1e-5 { return vec2f(0.); }
    return vec2f(a.y+u*(b.y-a.y)+v*(c.y-a.y),1.);
}

struct PrintBedQuad {
    origin:vec2f,
    pitch:f32,
    heights:vec4f,
}

fn print_bed_in_quad(quad:PrintBedQuad, f:vec2f)->f32 {
    let y=quad.heights;
    let side=select(y.y,y.z,f.y>=f.x);
    return y.x+max(f.x,f.y)*(side-y.x)+min(f.x,f.y)*(y.w-side);
}

fn print_bed_seam(c:PostCorner, at:vec2u, p:vec2f)->vec2f {
    let x=print_bed_post(c,at);
    let y=print_bed_post(c,at+vec2u(1u,1u));
    let a=print_bed_face(p,x,print_bed_post(c,at+vec2u(0u,1u)),y);
    if a.y>0. { return a; }
    return print_bed_face(p,x,y,print_bed_post(c,at+vec2u(1u,0u)));
}

fn print_bed_cached(p:vec2f, last:ptr<function,PrintBedQuad>)->vec2f {
    let f=(p-(*last).origin)/max(1e-6,(*last).pitch);
    if (*last).pitch>0. && all(f>=vec2f(0.)) && all(f<vec2f(1.)) {
        return vec2f(print_bed_in_quad(*last,f),1.);
    }
    let map=print_beds[0];
    if map.z==0u { return vec2f(0.); }
    let bin=vec2i(floor((p-bitcast<vec2f>(map.xy))*(1./1.125)));
    if any(bin<vec2i(0)) || any(bin>=vec2i(32)) { return vec2f(0.); }
    let row=print_beds[1u+u32(bin.x+32*bin.y)].xy;
    for(var i=0u;i<row.y;i++) {
        let n=row.x+3u*i;
        let place=bitcast<vec4f>(print_beds[n]);
        let ids=print_beds[n+2u];
        let rim=vec4i((vec4u(ids.w)>>vec4u(0u,5u,10u,15u))&vec4u(31u));
        let grid=(p-place.xy)/place.z;
        let at=vec2i(floor(grid));
        if any(at<rim.xz) || any(at>=rim.yw) { continue; }
        let quarters=(ids.w>>20u)&15u;
        let q=u32((at.x>>3)+2*(at.y>>3));
        let c=PostCorner(0u,place,bitcast<vec4f>(print_beds[n+1u]),ids);
        let sides=ids.z&15u;
        let seams=((sides&1u)!=0u && at.x<=1) || ((sides&2u)!=0u && at.x>=14)
            || ((sides&4u)!=0u && at.y<=1) || ((sides&8u)!=0u && at.y>=14);
        if !seams {
            if (quarters&(1u<<q))!=0u {
                let a=vec2u(at);
                let h=vec4f(print_bed_post(c,a).y,
                    print_bed_post(c,a+vec2u(1u,0u)).y,
                    print_bed_post(c,a+vec2u(0u,1u)).y,
                    print_bed_post(c,a+vec2u(1u,1u)).y);
                *last=PrintBedQuad(place.xy+vec2f(at)*place.z,place.z,h);
                return vec2f(print_bed_in_quad(*last,grid-vec2f(at)),1.);
            }
            continue;
        }
        // At a stitch a collapsed vertex moves one square along the side.
        // Read the triangle's actual XY footprint in the nearby squares.
        for(var z=max(rim.z,at.y-1);z<min(rim.w,at.y+2);z++) {
            for(var x=max(rim.x,at.x-1);x<min(rim.y,at.x+2);x++) {
                let k=u32((x>>3)+2*(z>>3));
                if (quarters&(1u<<k))==0u { continue; }
                let h=print_bed_seam(c,vec2u(u32(x),u32(z)),p);
                if h.y>0. { return h; }
            }
        }
    }
    return vec2f(0.);
}

/// Metres past a base ground hit at which the print shows its floor. Read
/// the same laid bed and vertical print as the eye pass. Only a recess needs
/// another query to see whether anything stands between the two surfaces.
fn print_recess_depth(p:vec3f, ray:vec3f)->f32 {
    if distance(frame.eye.xz,p.xz)>=11. || print_beds[0].z==0u { return 0.; }
    var chart:PrintBedQuad;
    let base=print_bed_cached(p.xz,&chart);
    if base.y==0. || abs(base.x-p.y)>=0.001 { return 0.; }
    var veil=print_veil(p.xz);
    let carpet=veil.snow>0.5;
    if !carpet { veil=print_in_ground(veil); }
    if veil.span.x<0.03 { return 0.; }
    let dx=vec2f(0.006,0.);
    let dy=vec2f(0.,0.006);
    let fade=1.-smoothstep(9.,11.,distance(p.xz,frame.eye.xz));
    var over=-fade*print_under(veil,p.xz,dx,dy).x;
    if over<0.002 { return 0.; }
    var a=0.;
    let stop=min(2.84,max(0.04,veil.span.x/max(0.035,abs(ray.y))+0.035));
    let steps=i32(clamp(ceil(stop/0.022),2.,130.));
    let step=stop/f32(steps);
    for(var i=1;i<=steps;i++) {
        let b=f32(i)*step;
        let at=p+b*ray;
        let bed=print_bed_cached(at.xz,&chart);
        if bed.y==0. { return 0.; }
        let v=print_veil(at.xz);
        var own=v;
        if !carpet { own=print_in_ground(v); }
        let fade=1.-smoothstep(9.,11.,distance(at.xz,frame.eye.xz));
        let under=at.y-bed.x-fade*print_under(own,at.xz,dx,dy).x;
        if under<=0. {
            return mix(a,b,saturate(over/max(1e-7,over-under)));
        }
        a=b;
        over=under;
    }
    return 0.;
}

