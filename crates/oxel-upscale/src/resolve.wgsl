// Pixel centres are half integers. Only the incoming raster is jittered.
// The history grid stays fixed even when the input is smaller.
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var flow: texture_2d<f32>;
@group(0) @binding(3) var mask: texture_2d<f32>;
@group(0) @binding(4) var history: texture_2d<f32>;
@group(0) @binding(5) var geometry: texture_2d<f32>;
@group(0) @binding(6) var result: texture_storage_2d<rgba16float,write>;
@group(0) @binding(7) var next: texture_storage_2d<rg32float,write>;
// Projection offset, exposure ratio (zero at a cut), use transmittance.
@group(0) @binding(8) var<uniform> params: vec4f;

fn peak(c: vec3f) -> f32 { return max(max(c.x,c.y),c.z); }

// Jitter can alternate between a leaf and the sky. The other side must
// still be here and moving with this edge, not leaving a trail behind it.
fn shared_edge(pixel: vec2i, last: vec2i, previous: f32, velocity: vec2f) -> bool {
    for (var n = 0; n < 9; n++) {
        let at = clamp(pixel+vec2i(n%3,n/3)-1,vec2i(0),last);
        let z = textureLoad(depth,at,0);
        if abs(z-previous) <= 0.04*max(z,previous) &&
            length(textureLoad(flow,at,0).xy-velocity)<0.75 {
            return true;
        }
    }
    return false;
}

@compute @workgroup_size(8,8)
fn resolve(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(result);
    if any(id.xy >= size) { return; }
    let source = textureDimensions(scene);
    let last = vec2i(source)-1;
    let point = vec2f(id.xy)+0.5;
    let sample_at = point*vec2f(source)/vec2f(size)+params.xy;
    let pixel = clamp(vec2i(floor(sample_at)),vec2i(0),last);
    let raw = textureLoad(scene,pixel,0);
    let z = textureLoad(depth,pixel,0);
    let velocity = textureLoad(flow,pixel,0).xy;
    var reactive = saturate(textureLoad(mask,pixel,0).r);
    if params.w > 0. {
        reactive = select(saturate(1.-raw.a),1.,raw.a>1.);
    }

    // Bound the old signal by the colours still visible around this sample.
    // For enlargement use a tent for missing samples, favouring measurements
    // that actually fell inside this output pixel over interpolated ones.
    var filtered=false;
    var support_light=vec3f(0.);
    var second=vec3f(0.);
    var lo = raw;
    var hi = raw;
    var sum = vec4f(0.);
    var total = 0.;
    var closest=z;
    var farthest=z;
    var mixed_depth = false;
    var split_motion = false;
    var spatial = vec4f(0.);
    let offset = sample_at-(vec2f(pixel)+0.5);
    for (var y = -1; y < 2; y++) {
        for (var x = -1; x < 2; x++) {
            let tap = clamp(pixel+vec2i(x,y),vec2i(0),last);
            let colour = textureLoad(scene,tap,0);
            let d = textureLoad(depth,tap,0);
            closest=max(closest,d);
            farthest=min(farthest,d);
            let same_layer=abs(d-z)<=0.08*max(d,z);
            if params.w>1.5 && same_layer && textureLoad(mask,tap,0).r>0. {
                filtered=true;
            }
            if x!=0 || y!=0 {
                second=max(second,min(support_light,colour.rgb));
                support_light=max(support_light,colour.rgb);
            }
            lo = min(lo,colour);
            hi = max(hi,colour);
            let tent = max(vec2f(0.),1.-abs(offset-vec2f(f32(x),f32(y))));
            let weight = tent.x*tent.y;
            sum += weight*colour;
            total += weight;
            // Across a moving silhouette neither layer owns the entire
            // output pixel. Estimate its coverage from this picture alone.
            if !same_layer {
                mixed_depth = true;
                if length(textureLoad(flow,tap,0).xy-velocity)>=0.75 {
                    split_motion = true;
                }
            }
            let distance = abs(offset-vec2f(f32(x),f32(y)));
            let wing = max(1.5-distance,vec2f(0.));
            let kernel = select(0.5*wing*wing,0.75-distance*distance,distance<vec2f(0.5));
            spatial += kernel.x*kernel.y*colour;
        }
    }
    let native = all(source==size);
    // A line has support on both sides. A single bright neighbour
    // through a moving gap is a weaker estimate of its brightness.
    let moving_limit=0.5*(second+support_light);
    var colour = select(sum/max(total,0.001),raw,native);
    if split_motion && reactive<0.1 {
        var estimate=spatial.rgb;
        if filtered {
            let centre=min(colour.rgb,moving_limit);
            estimate=mix(estimate,centre,select(0.1,0.3,native));
        }
        colour = vec4f(estimate,colour.a);
    }
    let confidence = select(clamp(1.15-2.*dot(offset,offset),0.1,1.),1.,native);
    var age = confidence;
    let detail=filtered && reactive<0.1 && (params.z<=0. || (!split_motion && length(velocity)<0.03));
    // At a moving boundary only the current frame can support a highlight.
    // Bound the centre before carrying it over to another pixel.
    if filtered && !detail && reactive<0.1 {
        colour=vec4f(min(colour.rgb,moving_limit),colour.a);
    }
    // Fractional surfaces already integrate the area around each jittered
    // tap. Trust the taps inside this output pixel. Interpolation fills a
    // missing sample at a cut, but carries little weight after that.
    if detail {
        let d=abs(offset)*vec2f(size)/vec2f(source);
        let hit=all(d<vec2f(0.5));
        if hit { colour = raw; }
        age=select(0.01,max(0.06,1.-3.*dot(d,d)),hit);
    }
    var tracked=false;
    let before = point-velocity;
    if params.z > 0. && all(before>=vec2f(0.)) && all(before<vec2f(size)) && reactive < 1. {
        let pos = before-0.5;
        let base = vec2i(floor(pos));
        let f = fract(pos);
        let speed = length(velocity);
        var old = vec4f(0.);
        var mass = 0.;
        var support = 0.;
        // Forward travel changes reverse depth even on the same surface.
        // Allow more change under fast motion, with a shorter colour history.
        let tolerance = mix(0.04,0.18,smoothstep(0.,16.,speed));
        for (var i = 0; i < 4; i++) {
            let corner = vec2i(i%2,i/2);
            let tap = clamp(base+corner,vec2i(0),vec2i(size)-1);
            let prior = textureLoad(geometry,tap,0).xy;
            let w = select(1.-f,f,corner==vec2i(1));
            let weight = w.x*w.y;
            if weight>0. && prior.y!=0. {
                let value = textureLoad(history,tap,0)*vec4f(vec3f(params.z),1.);
                let match_z = abs(prior.x-z) <= tolerance*max(z,prior.x);
                // When motion stops, keep matching colours but reject a
                // departing foreground, even at the same depth.
                let stopped = speed < 0.03 && prior.y < 0.;
                let change = peak(abs(value.rgb-colour.rgb));
                let close = change < 0.08*max(0.001,peak(max(value.rgb,colour.rgb)));
                let compatible = match_z || (reactive<0.1 &&
                    shared_edge(pixel,last,prior.x,velocity));
                if compatible && (!stopped || close) {
                    old += value*weight;
                    support += weight;
                    mass += weight*abs(prior.y);
                }
            }
        }
        if support > 0. {
            old /= support;
            var slack = (hi-lo)*0.05;
            if speed < 0.03 && reactive == 0. && any(old!=clamp(old,lo,hi)) {
                // A wire can straddle two rows and miss all nine fresh
                // samples. Keep contrast with either side of the edge,
                // but still clamp uniform changes in lighting immediately.
                let here = vec2i(id.xy);
                let end = vec2i(size)-1;
                let up = textureLoad(history,max(here-vec2i(0,1),vec2i(0)),0);
                let down = textureLoad(history,min(here+vec2i(0,1),end),0);
                let left = textureLoad(history,max(here-vec2i(1,0),vec2i(0)),0);
                let right = textureLoad(history,min(here+vec2i(1,0),end),0);
                let centre = textureLoad(history,here,0);
                let vertical = max(abs(centre-up),abs(centre-down));
                let horizontal = max(abs(centre-left),abs(centre-right));
                slack += vec4f(max(vertical.rgb,horizontal.rgb)*params.z,0.);
            }
            old = clamp(old,lo-slack,hi+slack);
            // A stationary canopy needs more than one cycle to settle.
            let still = select(15.,31.,mixed_depth && !split_motion && reactive==0.);
            let cap = mix(still,4.,smoothstep(0.03,4.,speed));
            let kept = min(mass,cap)*(1.-reactive);
            tracked=kept>0.;
            age += kept;
            colour = mix(colour,old,kept/age);
        }
    }
    // Mark motion in the sign so a stopped background cannot borrow a
    // departing foreground. A reactive pixel must not leak into the next frame.
    // At a cut the renderer can only supply the unknown-motion sentinel.
    // A real vector still identifies moving objects in that first picture.
    let stationary = length(velocity)<0.03 ||
        (params.z<=0. && any(abs(velocity)>=vec2f(size)));
    let signed_age = select(-age,age,stationary)*(1.-reactive);
    // An isolated flash through a tiny hole should not outshine every
    // stationary neighbour still within this edge's depth range. Let
    // sustained light enter from the current frame even on a dark edge.
    if detail && stationary && tracked && mixed_depth {
        var beside=vec3f(0.);
        var known=false;
        for(var i=0;i<9;i++) {
            if i!=4 {
                let at=clamp(vec2i(id.xy)+vec2i(i%3,i/3)-1,vec2i(0),vec2i(size)-1);
                let prev=textureLoad(geometry,at,0).xy;
                if prev.y>0. && prev.x>=0.96*farthest && prev.x<=1.04*closest {
                    beside=max(beside,textureLoad(history,at,0).rgb);
                    known=true;
                }
            }
        }
        if known {
            beside=max(lo.rgb,beside*params.z);
            colour=vec4f(min(colour.rgb,beside+0.075*support_light),colour.a);
        }
    }
    if filtered && !detail && reactive<0.1 {
        colour=vec4f(min(colour.rgb,moving_limit),colour.a);
    }
    textureStore(result,id.xy,colour);
    textureStore(next,id.xy,vec4f(z,signed_age,0.,0.));
}
