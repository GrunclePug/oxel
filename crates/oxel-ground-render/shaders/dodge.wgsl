// How bright clouds are over wide areas of the picture, for one that shows clouds in the sun and
// ground in the shade at once: the guided filter of He, Sun and Tang (2010) in small. It
// gives two numbers a and b for each place, and a pixel lies in an area of clouds as bright as
// a * its own light + b, in powers of two. Only clouds count, each pixel by its share of them,
// so neither trees before them nor the blue between them make a rim of light. The style reads
// the map in `behind_clouds`: a and b times their weight, the share of clouds and the weight.

/// Powers of two of light after the exposure that count, so that a night does not reach
/// beyond the numbers of the map.
const DODGE_RANGE=vec2f(-6.,8.);
/// Two parts of an area belong together when they are less than this apart, as a variance.
/// The sunlit and the shaded folds of a cloud do.
const DODGE_EDGE=8.;
/// Pixels of the picture for one of the map.
const DODGE_CELL=8.;
/// Half the width of an area as a share of the height of the picture.
const DODGE_WIDE=0.1;
/// Clouds are drawn before the land for an eye from so far below the lowest one on, m, see
/// `NEAR` in `deck.rs`.
const DODGE_NEAR_M=400.;
/// Folds are no more powers of two than this from the clouds around. What is lies before them.
const DODGE_FOLD=1.5;
fn dodge_powers(light:f32)->f32 { return clamp(log2(max(light,1e-6)),DODGE_RANGE.x,DODGE_RANGE.y); }
fn dodge_luma(rgb:vec3f)->f32 { return dot(rgb,vec3f(0.2126,0.7152,0.0722)); }
/// How much of the clouds on the way of a pixel are before what shows there, by its depth.
fn dodge_before(uv:vec2f, depth:f32)->f32 {
    if depth<=0. { return 1.; }
    let here=frame.deck[0].w;
    if here<frame.deck[3].x-DODGE_NEAR_M { return 0.; }
    let to=unproject(uv,depth)-frame.eye.xyz;
    let far=length(to);
    let span=deck_span(here,to/max(far,1e-6));
    if span.x>=span.y { return 0.; }
    return saturate((far-span.x)/(span.y-span.x));
}
/// Mean and mean square of the clouds below one of the map, both times their weight.
@fragment fn dodge_gather_fs(f:Fullscreen)->@location(0) vec4f {
    var sum=vec4f(0.);
    var visible=0.;
    let dims=vec2i(textureDimensions(behind_clouds));
    for(var i=0;i<16;i++) {
        let uv=f.uv+(vec2f(f32(i&3),f32(i>>2u))-1.5)*(0.25*DODGE_CELL)*frame.viewport.zw;
        let before=dodge_before(uv,behind_depth(uv));
        if before<=0. { continue; }
        let px=clamp(vec2i(uv*vec2f(dims)),vec2i(0),dims-1);
        let share=1.-textureLoad(behind_clouds,px,0).a;
        let shows=share*before;
        let v=dodge_powers(dodge_luma(behind_at(uv)*frame.gains.rgb));
        sum+=vec4f(shows*v,shows*v*v,share,shows);
        visible+=1.;
    }
    return vec4f(sum.xy/16.,sum.z/max(visible,1.),sum.w/16.);
}
/// Mean along one side of an area, but for the share of clouds here.
fn dodge_along(uv:vec2f, way:vec2f)->vec4f {
    let size=vec2f(textureDimensions(behind));
    let pairs=clamp(round(0.5*DODGE_WIDE*size.y),1.,24.);
    let here=textureSampleLevel(behind,behind_sampler,uv,0.);
    var sum=here;
    for(var i=0;i<24;i++) {
        if f32(i)<pairs {
            // Half way between two texels, which has the mean of both.
            let off=(2.*f32(i)+1.5)*way/size;
            sum+=2.*(textureSampleLevel(behind,behind_sampler,uv-off,0.)+textureSampleLevel(behind,behind_sampler,uv+off,0.));
        }
    }
    sum/=1.+4.*pairs;
    return vec4f(sum.xy,here.z,sum.w);
}
@fragment fn dodge_across_fs(f:Fullscreen)->@location(0) vec4f { return dodge_along(f.uv,vec2f(1.,0.)); }
@fragment fn dodge_down_fs(f:Fullscreen)->@location(0) vec4f { return dodge_along(f.uv,vec2f(0.,1.)); }
/// The same, and then a and b of the area.
@fragment fn dodge_solve_fs(f:Fullscreen)->@location(0) vec4f {
    let all=dodge_along(f.uv,vec2f(0.,1.));
    if all.w<1e-4 { return vec4f(0.,0.,all.z,0.); }
    let mean=all.xy/all.w;
    let varies=max(mean.y-mean.x*mean.x,0.);
    let a=varies/(varies+DODGE_EDGE);
    return vec4f(vec2f(a,mean.x*(1.-a))*all.w,all.z,all.w);
}
/// How much of a pixel is cloud, for `dodged`. Snow in the sun is as bright as they are and
/// stays so.
fn dodge_clouds(uv:vec2f)->f32 {
    // Without clouds there is one texel of nothing.
    if textureDimensions(behind_clouds).x<=1u { return 0.; }
    let offset=select(vec2f(0.),frame.sampling.xy*frame.viewport.zw,
        frame.picture.upscale!=0u && frame.settings.x==0.);
    let at=uv+offset;
    let share=textureSampleLevel(behind_clouds,behind_sampler,at,0.).b;
    let own=behind_depth(at);
    if own<=0. { return share; }
    // The rim of a thing has some of the sky in it. Something dark is as much brighter there
    // as it has, and would else be a bright line before clouds that are held back.
    var sky=0.;
    for(var i=0;i<4;i++) {
        let there=uv+(vec2f(f32(i&1),f32(i>>1u))*2.-1.)*frame.viewport.zw;
        if behind_depth(there+offset)<=0. { sky=max(sky,dodge_luma(behind_at(there))); }
    }
    if sky>0. { return share*saturate(dodge_luma(behind_at(uv))/sky); }
    return share*dodge_before(at,own);
}
/// What a style shows of light behind it after the exposure, of which `clouds` is cloud:
/// areas of them brighter than `start` come down by `held` of their powers of two over it.
/// What is in them stands out more by `folds`, as the curve to white leaves little between
/// two bright tones.
fn dodged(uv:vec2f, exposed:vec3f, clouds:f32, start:f32, held:f32, folds:f32)->vec3f {
    if clouds<=0. { return exposed; }
    let line=textureSampleLevel(behind_clouds,behind_sampler,uv,0.);
    if line.w<1e-4 { return exposed; }
    let own=dodge_powers(dodge_luma(exposed));
    let wide=(line.x*own+line.y)/line.w;
    let over=max(wide-log2(start),0.);
    // Softly from there on.
    let down=over*over/(over+0.25);
    let fold=clamp(own-wide,-DODGE_FOLD,DODGE_FOLD);
    return exposed*exp2(clouds*(folds*min(down,1.)*fold-held*down));
}
