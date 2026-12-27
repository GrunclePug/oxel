/// Share of the sun that gets to the water along `path` metres of a line of sight below
/// the surface, weighed by what of its light comes back out, `thin` less for each metre.
/// The shadow of a thing lies in all the water that it falls through. Laid on the surface
/// it would look like a second sheet of water over the first.
fn water_sunlit(w:Water, ray:vec3f, path:f32, thin:f32)->f32 {
    if w.sky_open<=0. { return 0.; }
    let level=frame.picture.water_mirrors_and_shadows;
    // Simple level and very shallow water reuse the surface shadow directly.
    if level<=1u || path<0.08 { return w.sun; }
    let share=1.-exp(-max(thin,1e-3)*path);
    let dice=pixel_dice(w.uv*frame.viewport.xy);
    // Where little light comes from within, nobody sees how its shadow lies.
    let most=select(1.,2.,level>=3u && frame.settings.y>1.5 && w.pixel<0.03);
    let count=i32(clamp(ceil(5.*share),1.,most));
    var sum=0.;
    for(var i=0;i<count;i++) {
        let s=-log(1.-share*(f32(i)+dice)/f32(count))/max(thin,1e-3);
        sum+=unblocked_at(w.p+ray*s,frame.sun.xyz,-ray.y*s);
    }
    return w.sky_open*sum/f32(count);
}
// One wet interface for every level. Suspended loads are solid volume
// fractions. All normals refer to the physical mesh.
fn style_water(w:Water) -> vec3f {
    let uv=w.uv;
    let v=w.view;
    let d=max(w.depth,0.);
    let water_g=-w.n.xz/max(w.n.y,0.05);
    let bed_g=-w.bed.xz/max(w.bed.y,0.05);
    let grad=water_g-bed_g;
    let slope=max(length(grad),1e-6);
    // Young-Laplace capillary length sqrt(sigma / (rho * g)) of water at 20 °C.
    // Pixel footprint attenuates the bank curl before it becomes smaller than one sample.
    // On gentle ramps and beaches the capillary rise is microscopic; keep the curl for steep walls.
    let lc=0.002724/max(frame.ripples[2].w,0.05);
    let pixel=w.edge/slope;
    let rise=exp(-d/(lc*slope))*lc/(lc+pixel)*smoothstep(0.25,1.0,slope);
    let ripples=water_ripples(w);
    let g=water_g-grad/max(1.,slope)*rise+ripples.slope;
    let surface=normalize(vec3f(-g.x,1.,-g.y));
    let n=normalize(surface+v*max(0.,0.001-dot(v,surface)));
    let geo_var=w.geo_var;
    let nv=clamp(dot(v,n),0.,1.);
    let ray=refract(-v,n,1./1.333);
    let cosine=max(0.06,-dot(ray,w.bed));
    let path=clamp(d*max(0.05,w.bed.y)/cosine,0.,d*5.);
    // Something that stands or floats in the water may catch the ray before
    // the bed does.
    var reach=path;
    let near=frame.phase.w;
    let level=frame.picture.water_mirrors_and_shadows;
    if level>=2u && d>0.04 && w.pixel<0.05 {
        let march=select(3,4,level>=3u);
        let bisect=select(2,3,level>=3u);
        var free=0.;
        for(var i=1;i<=march;i++) {
            let t=path*f32(i)/f32(march+1);
            let there=water_project(w.p+ray*t);
            let seen=behind_depth(there.xy);
            let within=there.z*seen-near;
            // Behind what the picture shows there, but not far behind.
            if within>0. && seen<w.z && there.z-near/seen<0.3+0.3*path {
                var hit=t;
                for(var k=0;k<bisect;k++) {
                    let mid=0.5*(free+hit);
                    let m=water_project(w.p+ray*mid);
                    if behind_depth(m.xy)*m.z>near { hit=mid; } else { free=mid; }
                }
                reach=hit;
                break;
            }
            free=t;
        }
    }
    let q=water_project(w.p+ray*reach);
    let rim=min(q.xy,1.-q.xy);
    let within=smoothstep(0.,0.05,min(rim.x,rim.y));
    // Match the bilinear footprint to the depth test. Exclude the sky,
    // off-screen clamps (which stretch the last row), and foreground occluders.
    let lookup=clamp(q.xy,vec2f(0.),vec2f(1.));
    // Compute refracted bed and lookup derivatives before divergent branches (WGSL uniformity).
    let hit_bed=w.p+ray*path;
    let bed_dx=dpdx(hit_bed);
    let bed_dy=dpdy(hit_bed);
    let var_uc=ripples.hidden_uc+vec2f(0.5*geo_var);
    let view_var=water_view_variance(v,var_uc);
    let cone_tot=var_uc+ripples.cone_var_uc;
    // Snell refraction spread across the underwater bed (1 - 1/n_water ≈ 0.25).
    let bed_cone=0.25*path*sqrt(max(cone_tot.x+cone_tot.y,0.));
    let refr_px=max(length(dpdx(lookup)*frame.viewport.xy),length(dpdy(lookup)*frame.viewport.xy));
    let z=behind_depth(lookup);
    let z0=behind_depth(uv);
    var base=behind_at(uv);
    if z0>0. {
        base=water_radiance(uv,unproject(uv,z0));
    }
    var under=base;
    var l=path;
    var bottom=w.p-vec3f(0.,d,0.);
    if z0>0. { bottom=unproject(uv,z0); }
    // An intervening wheel or bank in front of this water sample has
    // greater reversed depth even on a steep facet. Sky has depth zero.
    if q.z>frame.phase.w && z>0. && z<w.z && within>0. {
        let hit=unproject(lookup,z);
        let below=dot(w.p-hit,n);
        let front=dot(hit-w.p,ray);
        let miss=length(hit-w.p-ray*front);
        let margin=max(0.015,0.45*reach);
        let dz=frame.phase.w*(1./z-1./w.z);
        let corner=floor(lookup*frame.viewport.xy-0.5);
        let taps=vec4f(behind_depth((corner+vec2f(0.5,0.5))*frame.viewport.zw),
            behind_depth((corner+vec2f(0.5,1.5))*frame.viewport.zw),
            behind_depth((corner+vec2f(1.5,0.5))*frame.viewport.zw),
            behind_depth((corner+vec2f(1.5,1.5))*frame.viewport.zw));
        let ok=all(taps>vec4f(0.)) && all(taps<vec4f(w.z));
        let valid=select(0.,1.,ok)*within*smoothstep(0.,max(0.001,0.05*reach),min(min(below,front),dz))*
            (1.-smoothstep(0.,margin,miss));
        under=mix(base,water_radiance(lookup,hit),valid);
        l=mix(path,min(path*1.5,max(0.,front)),valid);
        bottom=mix(bottom,hit,valid);
    }
    // Close to the eye the ray lands beside the picture. There the bed itself
    // answers in Full, filtered at the true refracted footprint so wave bending
    // never point-samples sub-pixel gravel into 1-pixel speckles, fading smoothly
    // with pixel size so no hard bed/sky edge can appear.
    var bed_share=0.;
    if level>=3u && within<1. && w.pixel<0.10 {
        let clear=1.-smoothstep(0.08,0.2,abs(dot(unproject(uv,max(z0,1e-9))-hit_bed,w.bed)));
        let near_px=smoothstep(0.10,0.06,w.pixel);
        let share=select(0.,(1.-within)*clear*near_px,reach==path);
        bed_share=share;
        if share>0. {
            under=mix(under,bed_at_wide(hit_bed,bed_dx,bed_dy,max(w.pixel,bed_cone)),share);
            l=mix(l,path,share);
            bottom=mix(bottom,hit_bed,share);
        }
    }
    // Geometric particle cross section per unit liquid volume, 3φ/(2D).
    // The three representative diameters agree with the transport model.
    let cross_section=w.silt*1.5/vec3f(0.00025,0.000056,0.000008);
    let mineral=dot(cross_section,vec3f(1.));
    // Bubbles make it milky, and a wash for as long as they rise.
    let air=1.5*water_bubbles(w)/BUBBLE_M+water_milk(w)/max(d,0.01);
    let pigment=dot(cross_section,GRAINS_PALE)/max(1e-7,mineral);
    let body=water_medium(mineral,pigment,air);
    let lake=water_medium(0.,0.,0.);
    let stand=water_stands(w.p,d,w.pixel,w.soil,w.paved);
    let d_eff=d*stand;
    let l_eff=l*stand;
    // Silt fills the whole depth, and bubbles its upper part.
    let bubbly=0.232*air/max(body.turn,1e-6);
    let deep=mix(d_eff,min(d_eff,BUBBLES_DEEP_M),bubbly);
    let cloud=water_cloud(body.turn*d_eff,lake.absorb*deep+(body.absorb-lake.absorb)*d_eff);
    // Light that a cloud or a curved wavy lens takes from the picture of the bed
    // still comes through it from nearby; filter refracted `behind` samples when
    // waves minify the bed beyond one pixel so underwater stones never speckle.
    let veiled=1.-exp(-body.veil*l_eff);
    let refr_blur=select(0.,smoothstep(1.3,3.5,max(refr_px,bed_cone/max(w.pixel,1e-4))),level>=3u && bed_share<0.95);
    let blur_share=max(veiled,0.85*refr_blur);
    let wide=max(select(0.,0.5*l_eff/w.pixel,veiled>0.02),min(0.6*max(refr_px,bed_cone/max(w.pixel,1e-4)),5.));
    if blur_share>0.02 && wide>1.2 {
        let sample_uv=mix(uv,lookup,within);
        var sum=under;
        var taps=1.;
        for(var i=1;i<=6;i++) {
            let turn=2.39996*f32(i);
            let at=sample_uv+wide*sqrt(f32(i)*(1./6.))*vec2f(cos(turn),sin(turn))*frame.viewport.zw;
            let there=behind_depth(at);
            if there>0. && there<w.z { sum+=behind_at(at); taps+=1.; }
        }
        under=mix(under,sum/taps,blur_share);
    }
    // On the way down to the bed, and from there to the eye (absorption plus background
    // backscattering extinction so turbid glacial flour and muddy water obscure the bed
    // continuously as depth grows with zero hard bed-to-reflection edge).
    let trans=exp(-(body.absorb+body.bb)*l_eff);
    under*=exp(-body.fade*clamp(w.p.y-bottom.y,0.,d_eff))*trans*cloud.left*cloud.left;
    let sky=sky_irradiance(w.p,vec3f(0.,1.,0.),n,9u);
    var foam=vec4f(0.);
    if w.foam>0.002 || w.air>1e-4 { foam=water_foam(w); }
    let top=normalize(surface-vec3f(foam.y,0.,foam.z));
    let local_w=local_lights_water(w.p,n,top,v,2.*ripples.hidden+geo_var);
    let thin=dot(body.absorb-body.fade*ray.y,vec3f(0.3,0.5,0.2))+body.turn;
    let inside=sky+frame.sun.w*frame.insolation.xyz*(max(frame.sun.y,0.)*water_sunlit(w,ray,l,thin))+local_w.diffuse;
    let clouds=water_clouds(w,n);
    let through=(under+water_out(body.shine*(1.-trans)*(1.-cloud.sent)+cloud.sent)*inside*0.31831)*clouds.a+clouds.rgb;
    let reflected=water_reflect_aniso(w.p,n,reflect(-v,n),v,var_uc,ripples.cone_var_uc,w.pixel,w.uv*frame.viewport.xy);
    let sandy=w.soil*(1.-w.paved);
    let thin_fade=smoothstep(0.,max(1e-5,max(0.024*sandy,w.edge*1.25)),d_eff);
    let coverage=smoothstep(1e-5,1e-5+max(1e-5,w.edge*0.75),d)*stand*mix(1.,thin_fade,sandy);
    var whole=mix(through,reflected,water_mirrors(nv,view_var.x))+water_glint_aniso(w,n,var_uc+ripples.cone_var_uc)+local_w.glint;
    if foam.x>0.001 {
        // Light meets some 4 mm of the water in its films before it comes back, by
        // assumption, and takes the colour of the silt in there.
        let sun=frame.sun.w*frame.insolation.xyz*w.sun;
        let white=mix(FOAM_WHITE.x,FOAM_WHITE.y,foam.w)*0.31831*water_tint(w.silt,0.004)*(sky+sun*max(dot(top,frame.sun.xyz),0.)+local_w.foam);
        whole=mix(whole,white,foam.x);
    }
    return mix(base,whole,coverage);
}
