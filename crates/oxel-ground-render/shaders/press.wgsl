// Shortest displacement to the two half spaces. On a road and an edge the
// projection on either plane alone can clear both. If neither does, the
// two constraints meet on a line. Preserve the same shape when loads swap.
fn tread_shift(arm:vec3f,a:vec4f,b:vec4f)->vec3f {
    let n=a.xyz;
    let m=b.xyz;
    let u=-dot(arm,n)-a.w;
    let v=-dot(arm,m)-b.w;
    let first=max(0.,u)*n;
    if dot(first,m)>=v {return first;}
    let second=max(0.,v)*m;
    if dot(second,n)>=u {return second;}
    let c=dot(n,m);
    let side=m-c*n;
    let k=dot(side,side);
    // Opposing planes with no common point cannot be projected onto.
    if k<1e-8 {return select(first,second,v>u);}
    return u*n + side*((v-c*u)/k);
}

// Fleet wheel and the film on it. Two planes fit in the original 16 bytes
// per instance, including on the previous frame for motion vectors.
fn pressed_arm(at:vec3f,arm:vec3f,load:vec4u)->vec3f {
    if all(load==vec4u(0)) {return arm;}
    let a=vec4f(unpack2x16float(load.x),unpack2x16float(load.y));
    let b=vec4f(unpack2x16float(load.z),unpack2x16float(load.w));
    let rim=length(a.xyz);
    let stroke=max(length(at.yz)-rim,0.);
    if stroke<=0. || rim==0. {return arm;}
    let n=a.xyz/rim;
    let m=b.xyz/max(length(b.xyz),1e-8);
    let shift=tread_shift(arm,vec4f(n,a.w),vec4f(m,b.w));
    return arm+shift*min(1.,stroke/max(length(shift),1e-8));
}
