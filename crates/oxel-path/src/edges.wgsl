// Only actor edges need the four coverage samples. On one planar
// triangle the mean depth is the centre depth and shading is shared.
// Resolve actual coverage within this pixel, never across pixels.
@group(0) @binding(8) var covered: texture_multisampled_2d<f32>;
@group(0) @binding(9) var covered_z: texture_depth_multisampled_2d;

fn edge(pixel:vec2i, z:f32, tag:f32)->vec4f {
    if tag>=0. { return vec4f(0.); }
    var nearest=0.;
    var sum=0.;
    var count=0.;
    for(var i=0;i<4;i++) {
        let d=textureLoad(covered_z,pixel,i);
        nearest=max(nearest,d);
        sum+=d;
        count+=select(0.,1.,d>0.);
    }
    // Across a fold the mean can miss the centre by more than rounding
    // error. When the actor fills the pixel, use the same depth tolerance
    // as the front panel below. Keep the tighter test on silhouettes.
    const PANEL = 0.002;
    let tolerance=select(2.e-5,PANEL,count==4.);
    if count==0. || abs(sum/count-z)<=tolerance*z { return vec4f(0.); }
    var front=vec4f(0.);
    for(var i=0;i<4;i++) {
        let d=textureLoad(covered_z,pixel,i);
        if d>=nearest*(1.-PANEL) {
            front+=vec4f(textureLoad(covered,pixel,i).rgb,1.);
        }
    }
    // Missing samples have no actor. Leave their fraction of the loaded
    // picture alone. Weight the front panel uniformly, even in bright sun.
    let alpha=count*0.25;
    return vec4f(front.rgb*(alpha/front.w),alpha);
}
