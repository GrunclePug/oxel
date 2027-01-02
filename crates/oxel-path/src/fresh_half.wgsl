// A temporal denoiser downstream owns the history. Only this frame's
// indirect light is shared. Sun visibility and local lamps stay per pixel.
const FILTERED = false;
fn cached(p:vec3f,n:vec3f,light:vec3f)->vec3f { return light; }
fn unpack_normal(g:vec4f)->vec3f { return g.xyz; }
@group(0) @binding(10) var fresh: texture_2d<f32>;

// Cycle through all four positions, including thin stems and horizontal
// rails. The last cell can be one pixel wide or high.
fn offset_in_cell() -> vec2i {
    return vec2i(i32(view.seed & 1u), i32((view.seed >> 1u) & 1u));
}
fn representative(cell: vec2i) -> vec2i {
    return min(2 * cell + offset_in_cell(), vec2i(textureDimensions(depth)) - 1);
}
@fragment fn bounce_half(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let pixel = representative(vec2i(pos.xy));
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(normals, pixel, 0);
    if z <= 0. || shares(g.w).y == 0. || dot(g.xyz, g.xyz) < 0.5 { return vec4f(0.); }
    let p = position(pixel, z);
    if distance(p, view.eye) > view.reach { return vec4f(0.); }
    let n = normalize(g.xyz);
    let origin = p + (view.bias + 2e-4*distance(p,view.eye))*geometric(pixel,p,n);
    let key = u32(pixel.y)*textureDimensions(depth).x + u32(pixel.x) + view.seed;
    var uv = vec2f(dice(key),dice(key ^ 0x8da6b343u));
    // Stratify the cosine disk over six by six cells. A random shift
    // each frame keeps every cell uniform over the whole disk.
    if shares(g.w).x==11. && g.w>0. {
        let cell=vec2i(pos.xy)%vec2i(6);
        let phase=vec2f(dice(view.seed^0x53b08421u),dice(view.seed^0xa511e9b3u));
        uv=fract((vec2f(cell)+uv)/6. + phase);
    }
    let what = mask(dice(key ^ 0xb5297a4du));
    let sky = vec2f(dice(key ^ 0x68e31da4u),dice(key ^ 0x1b56c4e9u));
    let way = hemisphere(n,uv);
    // One ray, in a loop. Outside of one, the software driver of Mesa 25.2
    // follows a stray pointer for pixels that have returned above.
    var light=vec3f(0.);
    for (var i=0u; i<view.samples && i<1u; i++) { light+=incoming_light(origin,way,what,key,sky); }
    // Alpha is zero for empty cells and one for ordinary surfaces.
    // Ground stores one plus eye distance. Negate it for a nearby hit.
    if g.w>0. && shares(g.w).x == 11. && n.y > 0.5 {
        let dist=distance(p,view.eye);
        let footprint=(2.*dist)/f32(textureDimensions(depth).y);
        let reached=travel>12.*footprint;
        return vec4f(light,select(-1.,1.,reached)*(1.+dist));
    }
    return vec4f(clamp(light,vec3f(0.),vec3f(65000.)),1.);
}

// Interpolate irradiance only on the same object, facing the same way
// and near the same tangent plane. Never fetch albedo from a neighbour.
fn gather(pixel: vec2i, p: vec3f, n: vec3f, owner: f32, span: f32) -> vec4f {
    let at = 0.5 * vec2f(pixel - offset_in_cell());
    let lo = vec2i(floor(at));
    let hi = vec2i(textureDimensions(fresh)) - 1;
    var sum = vec4f(0.);
    let ground = owner==11. && n.y>0.5;
    var away_weight = 0.;
    var away_light = vec3f(0.);
    for (var i = 0; i < 4; i++) {
        let tap = vec2i(i & 1, i >> 1);
        let cell = clamp(lo + tap, vec2i(0), hi);
        let q = representative(cell);
        let sample = textureLoad(fresh, cell, 0);
        let g = textureLoad(normals, q, 0);
        let align = dot(g.xyz, n);
        if sample.w != 0. && shares(g.w).x == owner && align > 0.75 {
            let other = position(q, textureLoad(depth, q, 0));
            let away = abs(dot(other - p, n));
            let weight = 1. - abs(fract(at) - vec2f(tap));
            let w = weight.x * weight.y * saturate(1. - away / span) * saturate(4. * align - 3.);
            if ground && sample.w > 1. {
                away_weight += w;
                away_light += w*sample.rgb;
            } else {
                sum += w*vec4f(sample.rgb,1.);
            }
        }
    }
    // Across the seven by seven neighbourhood, average only light
    // that travelled well beyond its footprint. Weight short paths and
    // the chance of clearing an obstruction close to the receiver.
    if ground && (away_weight>0. || sum.w<=0.) {
        let dist=distance(p,view.eye);
        let half_extent=max(span*9.,0.001);
        var average=vec4f(0.);
        var all_taps=vec4f(0.);
        var close_taps=vec4f(0.);
        var far_taps=0.;
        let center=vec2i(round(at));
        for(var j=-3;j<=3;j+=1) {
            for(var i=-3;i<=3;i+=1) {
                let cell=clamp(center+vec2i(i,j),vec2i(0),hi);
                let sample=textureLoad(fresh,cell,0);
                let different=abs(abs(sample.w)-(1.+dist))/half_extent;
                let w=select(0.,1.-different*different,abs(sample.w)>1. && different<1.);
                let value=vec4f(sample.rgb,1.)*w;
                all_taps+=value;
                let rel=vec2f(cell)-at;
                let local=exp2(-0.75*dot(rel,rel));
                close_taps+=select(vec4f(0.),value*local,sample.w<0.);
                far_taps+=select(0.,w*local,sample.w>1.);
                average+=select(vec4f(0.),value,sample.w>1.);
            }
        }
        sum += vec4f(away_weight * select(away_light/max(away_weight,1.e-6),average.rgb/max(average.w,1.e-6),average.w>0.),0.);
        sum.w += away_weight;
        if close_taps.w+far_taps>0.05 {
            return close_taps+vec4f(average.rgb/max(average.w,1.e-6),1.)*far_taps;
        }
        if sum.w<=0. { return all_taps; }
    }
    return sum;
}

@fragment fn direct_light(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(pos.xy);
    let z = textureLoad(depth, pixel, 0);
    let g = textureLoad(normals, pixel, 0);
    let tag = shares(g.w);
    if z <= 0. || tag.y == 0. || dot(g.xyz, g.xyz) < 0.5 { discard; }
    let p = position(pixel, z);
    let d = distance(p, view.eye);
    if d > view.reach { discard; }
    let n = normalize(g.xyz);
    let origin = p + (view.bias + 2e-4 * d) * geometric(pixel, p, n);
    let key = u32(pixel.y) * textureDimensions(depth).x + u32(pixel.x) + view.seed;
    let what = mask(dice(key ^ 0xb5297a4du));
    let uv = vec2f(dice(key ^ 0x68e31da4u), dice(key ^ 0x1b56c4e9u));
    let direct = solar(origin, n, tag.z, uv, what) + local_sum(origin, n, what);
    let span = 0.002 + 2. * d / f32(textureDimensions(depth).y);
    let nearby = gather(pixel, p, n, tag.x, span);
    var indirect = nearby.rgb / max(nearby.w, 1e-6);
    if tag.x==11. && nearby.w<=0. {
        indirect = view.diffuse * (INV_PI*(0.5+0.5*n.y));
    } else if nearby.w <= 0. {
        // A thin or newly revealed face may have no matching sample. Test
        // its sky visibility here, so a dark post cannot borrow bright sky.
        let up = hemisphere(n, uv);
        if up.y > 0. && open_budget(origin, up, what, 96u) {
            indirect = sky_light(up);
        }
    }
    let base = textureLoad(albedo, pixel, 0);
    return vec4f(tag.y * base.rgb * (direct + sky_share(g.w, base.w) * indirect), 0.);
}
