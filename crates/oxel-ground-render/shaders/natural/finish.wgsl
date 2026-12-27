/// Light that is middle grey on the screen.
const NAT_MIDDLE=0.18;
// AgX keeps the hue of bright sand and snow where a per-channel curve would
// push them to yellow and white. Fit by B. Wrensch to T. Sobotka's transform.
fn nat_tonemap(c:vec3f)->vec3f {
    let into=mat3x3f(0.842479062253094,0.0423282422610123,0.0423756549057051,
        0.0784335999999992,0.878468636469772,0.0784336,
        0.0792237451477643,0.0791661274605434,0.879142973793104);
    let back=mat3x3f(1.19687900512017,-0.0528968517574562,-0.0529716355144438,
        -0.0980208811401368,1.15190312990417,-0.0980434501171241,
        -0.0990297440797205,-0.0989611768448433,1.15107367264116);
    // It gets to white 6.5 powers of two over middle grey, which is far for a day outside:
    // snow in the sun would be grey. So the brighter half goes there faster, and the
    // darker one stays as it is.
    var v=log2(max(into*c,vec3f(1e-10))/NAT_MIDDLE);
    let over=max(v,vec3f(0.));
    let whole=log2(frame.picture.finish_white_at/NAT_MIDDLE);
    v+=over*over/(over+1.)*((6.5/whole-1.)*(whole+1.)/whole);
    let x=clamp((v+10.)/16.5,vec3f(0.),vec3f(1.));
    let x2=x*x;
    let x4=x2*x2;
    var y=15.5*x4*x2-40.14*x4*x+31.96*x4-6.868*x2*x+0.4298*x2+0.1191*x-0.00232;
    // A little contrast and colour, as a camera profile would add. Too much of it makes the
    // middle tones dark and the shade orange.
    y=pow(max(y,vec3f(0.)),vec3f(frame.picture.finish_contrast));
    let luma=dot(y,vec3f(0.2126,0.7152,0.0722));
    y=vec3f(luma)+frame.picture.finish_colour*(y-luma);
    return pow(max(back*y,vec3f(0.)),vec3f(2.2));
}
/// `clouds` as `dodge_clouds` has it.
fn nat_exposed(uv:vec2f, clouds:f32)->vec3f {
    return nat_tonemap(dodged(uv,behind_at(uv)*frame.gains.rgb,clouds,
        frame.picture.finish_bright_clouds_from,frame.picture.finish_holds_back_bright_clouds,
        frame.picture.finish_folds_in_bright_clouds));
}
fn nat_bright(rgb:vec3f)->f32 { return sqrt(dot(rgb,vec3f(0.2126,0.7152,0.0722))); }
// Recover local texture contrast on the display grid, outside the feedback
// loop. Leave silhouettes and sharp highlights alone to avoid bright rims.
fn nat_restore_contrast(uv:vec2f, color:vec3f)->vec3f {
    let d=1./vec2f(textureDimensions(behind));
    let mid=nat_bright(color);
    let x=vec2f(d.x,0.);
    let y=vec2f(0.,d.y);
    let a=nat_bright(max(vec3f(0.),behind_at(uv-x)));
    let b=nat_bright(max(vec3f(0.),behind_at(uv+x)));
    let c=nat_bright(max(vec3f(0.),behind_at(uv-y)));
    let e=nat_bright(max(vec3f(0.),behind_at(uv+y)));
    let centre=nat_bright(max(vec3f(0.),behind_at(uv)));
    let low=min(centre,min(min(a,b),min(c,e)));
    let high=max(centre,max(max(a,b),max(c,e)));
    let detail=1.-smoothstep(0.25,0.7,(high-low)/max(high,1.e-5));
    let change=(centre-0.25*(a+b+c+e))/max(centre,1.e-5);
    let gain=clamp(change*1.2,-0.18,0.18)*detail;
    return color*(1.+gain*saturate((1.-mid)*3.));
}
// Soften only the edges multisampling cannot see: water, glass and dust.
fn nat_antialias(uv:vec2f, c:vec3f, clouds:f32)->vec3f {
    let d=frame.viewport.zw;
    let a=nat_bright(nat_exposed(uv+vec2f(-d.x,-d.y),clouds));
    let b=nat_bright(nat_exposed(uv+vec2f( d.x,-d.y),clouds));
    let e=nat_bright(nat_exposed(uv+vec2f(-d.x, d.y),clouds));
    let f=nat_bright(nat_exposed(uv+vec2f( d.x, d.y),clouds));
    let m=nat_bright(c);
    let lo=min(m,min(min(a,b),min(e,f)));
    let hi=max(m,max(max(a,b),max(e,f)));
    if hi-lo<max(0.05,hi*0.25) {return c;}
    let grad=vec2f(e+f-a-b,a+e-b-f);
    let step=clamp(grad/(min(abs(grad.x),abs(grad.y))+max((a+b+e+f)*0.035,0.006)),vec2f(-5.),vec2f(5.))*d;
    let pair=(nat_exposed(uv-step/6.,clouds)+nat_exposed(uv+step/6.,clouds))*0.5;
    return mix(c,pair,0.6);
}
fn nat_occlusion(uv:vec2f, p:vec3f, n:vec3f)->f32 {
    let radius=0.58;
    let pixels=clamp(radius*frame.viewport.y/length(p-frame.eye.xyz),3.,60.);
    let direction=array<vec2f,12>(
        vec2f(0.12,0.),vec2f(-0.11,0.10), vec2f(0.02,-0.21), vec2f(0.16,0.21),
        vec2f(-0.32,-0.06),vec2f(0.32,-0.21),vec2f(-0.12,0.43),vec2f(-0.24,-0.47),
        vec2f(0.56,0.21), vec2f(-0.65,0.28),vec2f(0.35,-0.74),vec2f(0.29,0.89));
    var sum=0.;
    for (var i=0;i<12;i++){
        let v=uv+direction[i]*pixels*frame.viewport.zw;
        let q=unproject(v,max(1.e-7,behind_depth(v)));
        let diff=q-p;
        let d2=dot(diff,diff);
        let lambert=dot(diff,n)*inverseSqrt(max(0.000001,d2));
        sum+=max(0.,lambert-0.1)*max(0.,1.-d2/(radius*radius));
    }
    return clamp(1.-sum*(1.3/12.),0.5,1.);
}
fn style_finish(uv:vec2f)->vec3f {
    // Reconstructed colour is on the display grid. Depth and the inverse
    // projection are still on the displaced grid of the input raster.
    let temporal=frame.picture.upscale!=0u && frame.settings.x==0.;
    var at=uv;
    if temporal {
        at=(floor(uv*frame.viewport.xy+frame.sampling.xy)+0.5)*frame.viewport.zw;
    }
    let depth=behind_depth(at);
    let p=unproject(at,max(1.e-7,depth));
    var grad=cross(dpdy(p),dpdx(p));
    if temporal {
        // Adjacent output pixels can share one depth sample. Take the
        // differences one input texel apart instead.
        let right=at+vec2f(frame.viewport.z,0.);
        let down=at+vec2f(0.,frame.viewport.w);
        let dx=unproject(right,max(1.e-7,behind_depth(right)))-p;
        let dy=unproject(down,max(1.e-7,behind_depth(down)))-p;
        grad=cross(dy,dx);
    }
    let clouds=dodge_clouds(uv);
    var color=nat_exposed(uv,clouds);
    if inspect_material() { return color; }
    if temporal { color=nat_restore_contrast(uv,color); }
    if !temporal && frame.settings.y>0.5 { color=nat_antialias(uv,color,clouds); }
    let range=distance(p,frame.eye.xyz);
    if depth>0. && frame.settings.y>1.5 && range<75. {
        let normal=grad*inverseSqrt(max(1.e-16,dot(grad,grad)));
        // Dust, mist and thrown water before it are not in its shade.
        var seen=(1.-smoothstep(45.,75.,range))*behind_shows(uv);
        if !temporal { seen*=haze_until(at,frame.phase.w/depth).a; }
        color*=mix(1.,nat_occlusion(at,p,normal),seen);
    }
    return color;
}
