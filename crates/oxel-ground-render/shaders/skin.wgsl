// Both the surface and what lies on it use the very same deformation, including
// in the previous picture. The caller supplies skin_joint and rotate_frame.
struct Screw { turn:vec4f, dual:vec4f }
struct SkinPoint {
    position:vec3f, linear:f32,
    joints_a:vec4u, joints_b:vec4u,
    weights_a:vec4f, weights_b:vec4f,
}
fn skin_bend(a:SkinPoint, who:u32, prev:bool)->Screw {
    let first=skin_joint(who,a.joints_a.x,prev);
    var sum=Screw(first.turn*a.weights_a.x,first.dual*a.weights_a.x);
    // Two quaternions stand for each turn. Take the one on the first's side.
    for (var i=1u; i<8u; i++) {
        let w=select(a.weights_a[i&3u],a.weights_b[i&3u],i>3u);
        if w==0. { break; }
        let s=skin_joint(who,select(a.joints_a[i&3u],a.joints_b[i&3u],i>3u),prev);
        let side=select(-w,w,dot(s.turn,first.turn)>=0.);
        sum.turn+=side*s.turn;
        sum.dual+=side*s.dual;
    }
    let size=inverseSqrt(max(1.e-12,dot(sum.turn,sum.turn)));
    return Screw(sum.turn*size,sum.dual*size);
}
fn skin_point(p:vec3f, s:Screw)->vec3f {
    let shift=2.*(s.turn.w*s.dual.xyz-s.dual.w*s.turn.xyz+cross(s.turn.xyz,s.dual.xyz));
    return rotate_frame(p,s.turn)+shift;
}
// Preserve limb girth around a joint. At a fold such as the armpit the
// weighted mean of the individual places avoids swelling the cloth.
fn skin_place(a:SkinPoint, who:u32, s:Screw, prev:bool)->vec3f {
    let whole=skin_point(a.position,s);
    if a.linear<0.01 { return whole; }
    var mean=vec3f(0.);
    for (var i=0u; i<8u; i++) {
        let w=select(a.weights_a[i&3u],a.weights_b[i&3u],i>3u);
        if w==0. { break; }
        mean+=w*skin_point(a.position,skin_joint(who,select(a.joints_a[i&3u],a.joints_b[i&3u],i>3u),prev));
    }
    return mix(whole,mean,a.linear);
}
