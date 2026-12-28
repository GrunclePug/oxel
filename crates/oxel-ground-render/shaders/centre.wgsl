// The next pass tests one sample at the pixel centre. On one face,
// reciprocal depth is a plane and the four offsets sum to zero. Taking
// the nearest corner here can bury shallow water even on a flat beach.
// At a silhouette keep the foreground: the spread grows or the opposite
// samples no longer straddle the centre by equal amounts.
fn centre_depth(z:vec4f)->f32 {
    let near=max(max(z.x,z.y),max(z.z,z.w));
    let far=min(min(z.x,z.y),min(z.z,z.w));
    let mean=dot(z,vec4f(0.25));
    let plane=far>0.98*near && abs(near+far-2.*mean)<5e-6*near;
    return select(near,mean,plane);
}
