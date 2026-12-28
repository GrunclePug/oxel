// The next pass tests one sample at the pixel centre. On one face,
// reciprocal depth is a plane and the four offsets sum to zero. Taking
// the nearest corner here can bury shallow water even on a flat beach.
// At a silhouette keep the foreground. Measure departure from a plane
// relative to the slope across the pixel, so two nearly tangent faces
// of the same object meet without a step in the resolved depth.
fn centre_depth(z:vec4f)->f32 {
    let near=max(max(z.x,z.y),max(z.z,z.w));
    let far=min(min(z.x,z.y),min(z.z,z.w));
    let mean=dot(z,vec4f(0.25));
    let bend=abs(near+far-2.*mean);
    let spread=near-far;
    let plane=far>0.98*near && bend<0.1*spread+5e-6*near;
    return select(near,mean,plane);
}
