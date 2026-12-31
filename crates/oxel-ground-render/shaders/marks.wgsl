// Paint, patches and spills on asphalt. Each is a shape in metres, and a pixel finds the
// share of itself that a shape covers. So a line stays sharp at any distance and does not
// flicker where it is thinner than a pixel.
//
// First come four numbers of the grid, then for each of its squares where its list begins
// and how long that is, then the lists, then the shapes. `marks.rs` writes it.
@group(0) @binding(29) var marks:texture_2d<f32>;
/// One of the list, which lies in rows of 1024.
fn marks_read(i:u32)->vec4f { return textureLoad(marks,vec2u(i&1023u,i>>10u),0); }

/// What lies on the asphalt at a point.
struct Marks {
    colour: vec3f,  // of the paint
    paint: f32,     // share of the area that somebody painted
    left: f32,      // share of that paint that traffic and frost have left
    patched: f32,   // younger asphalt in a hole that somebody filled
    seam: f32,      // tar along the edge of such a patch, or over a crack
    oil: f32,       // what cars have dripped
}
/// The share of a pixel `wide` across that a stripe covers whose middle is `off` away.
fn marks_stripe(off:f32, half_width:f32, wide:f32)->f32 {
    return saturate((half_width-off)/wide+0.5)-saturate((-half_width-off)/wide+0.5);
}
/// Width of a pixel along a direction on the ground, up to twice what the lists of
/// `marks.rs` look around each shape.
fn marks_wide(way:vec2f, dx:vec2f, dy:vec2f)->f32 {
    return clamp(length(vec2f(dot(way,dx),dot(way,dy))),0.0004,1.5);
}
/// Metres of paint up to a point of a broken line.
fn marks_dashes(s:f32, dash:f32, period:f32)->f32 {
    let n=floor(s/period);
    return n*dash+min(s-n*period,dash);
}
fn marks_cover(kind:u32, period:f32, a:vec4f, b:vec4f, p:vec2f, dx:vec2f, dy:vec2f)->f32 {
    if kind==0u || kind==3u {
        // A bar from one place to another: its middle, its direction and half its size.
        let q=p-a.xy;
        let across=vec2f(-a.w,a.z);
        let along=dot(q,a.zw);
        let c=marks_stripe(along,b.x,marks_wide(a.zw,dx,dy))
            *marks_stripe(dot(q,across),b.y,marks_wide(across,dx,dy));
        if kind==0u || c<=0. { return c; }
        // A pixel far down the road covers some dashes and gaps, and sees their mean.
        let wide=max(length(vec2f(dot(a.zw,dx),dot(a.zw,dy))),0.0004);
        let s=along+b.x+b.z;
        return c*(marks_dashes(s+0.5*wide,b.w,period)-marks_dashes(s-0.5*wide,b.w,period))/wide;
    }
    if kind==1u {
        // A piece of a ring: its middle, radius and half its width, then the direction of
        // its own middle and half the angle that it spans.
        let q=p-a.xy;
        let r=length(q);
        let way=q/max(r,1e-5);
        var c=marks_stripe(r-a.z,a.w,marks_wide(way,dx,dy));
        if c>0. && b.x<3.14 {
            let around=abs(atan2(q.x*b.z-q.y*b.y,dot(q,b.yz)))*a.z;
            c*=marks_stripe(around,b.x*a.z,marks_wide(vec2f(-way.y,way.x),dx,dy));
        }
        return c;
    }
    // A triangle, its corners in order.
    var c=1.;
    let corners=array<vec2f,3>(a.xy,a.zw,b.xy);
    for(var i=0;i<3;i++) {
        let start=corners[i];
        let side=normalize(corners[(i+1)%3]-start);
        let inward=vec2f(-side.y,side.x);
        c*=saturate(dot(p-start,inward)/marks_wide(inward,dx,dy)+0.5);
    }
    return c;
}
/// `p` counts from the anchor of the mesh, and `dx` and `dy` are the steps to the next pixels.
fn marks_at(p:vec3f, dx:vec3f, dy:vec3f)->Marks {
    var m=Marks(vec3f(0.),0.,1.,0.,0.,0.);
    let grid=marks_read(0);
    if grid.z==0. { return m; }
    // Metres from the origin of the map. They repeat every 2304 m, and no road is that long.
    let wrapped=coarse(p).xz;
    let at=wrapped-2304.*round(wrapped*(1./2304.));
    let square=floor((at-grid.xy)*marks_read(1).x);
    if any(square<vec2f(0.)) || any(square>=grid.zw) { return m; }
    let list=marks_read(2u+u32(square.y*grid.z+square.x));
    let first=u32(list.x);
    // Even if every shape meets this square, its list cannot exceed
    // the 1024 by 8192 texture at three texels per shape.
    const MAX_SHAPES=1024u*8192u/3u;
    for(var i=0u;i<MAX_SHAPES;i++) {
        if i>=u32(list.y) {break;}
        let entry=marks_read(first+(i>>2u));
        let k=u32(entry[i&3u]);
        let head=marks_read(k);
        let c=marks_cover(u32(head.x)&3u,head.w,marks_read(k+1u),marks_read(k+2u),at,dx.xz,dy.xz);
        if c>0. {
            switch u32(head.x)>>2u {
                case 0u: {
                    // Two bars that meet share a pixel, so what they cover adds up.
                    let colour=unpack4x8unorm(u32(head.y)).rgb;
                    let sum=min(1.,m.paint+c);
                    m.left=mix(m.left,head.z,c/max(sum,1e-4));
                    m.colour=mix(m.colour,colour*colour,c/max(sum,1e-4));
                    m.paint=sum;
                }
                case 1u: {
                    m.patched=max(m.patched,c*head.z);
                    // It came after the paint.
                    m.paint*=1.-c;
                    m.oil*=1.-c;
                }
                case 2u: { m.seam=max(m.seam,c*head.z); }
                default: {
                    let q=(at-marks_read(k+1u).xy)/marks_read(k+1u).w;
                    m.oil=max(m.oil,head.z*(1.-smoothstep(0.2,1.,length(q))));
                }
            }
        }
    }
    return m;
}
