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
    // Near the horizon even a flat bed can span more than 2% of the
    // distance. Check the slope against the neighbouring pixel. Across
    // the four corners of the rotated sample square a plane spans
    // between sqrt(5)/4 and sqrt(10)/4 of one pixel's steepest rise.
    // A silhouette split two samples to two also has zero bend, but
    // changes the mean by at most half its jump to either neighbour.
    let slope=vec2f(dpdxFine(mean),dpdyFine(mean));
    let rise2=dot(slope,slope);
    // Standard 4x MSAA sample offsets from pixel centre (rotated square).
    let pred=mean+slope.x*vec4f(-0.125,0.375,-0.375,0.125)
                 +slope.y*vec4f(-0.375,-0.125,0.125,0.375);
    let err=abs(z-pred);
    let fit=max(max(err.x,err.y),max(err.z,err.w));
    // Reject wide-spread plane fits when either axial quad neighbour touches sky.
    let solid=f32(far>0.);
    let dsolid=vec2f(dpdxFine(solid),dpdyFine(solid));
    let covered=far>0. && dsolid.x==0. && dsolid.y==0.;
    let plane=far>0.98*near
        || (covered && spread*spread<=rise2 && rise2<=4.*spread*spread
            && fit<0.1*spread+5e-6*near);
    return select(near,mean,plane && bend<0.1*spread+5e-6*near);
}
