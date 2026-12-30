/// Share of the sun that gets to the water along `path` metres of a line of sight below
/// the surface, weighed by what of its light comes back out, `thin` less for each metre.
/// The shadow of a thing lies in all the water that it falls through. Laid on the surface
/// it would look like a second sheet of water over the first.
fn water_sunlit(w:Water, ray:vec3f, path:f32, thin:f32)->f32 {
    if w.sky_open<=0. { return 0.; }
    let level=frame.picture.water_mirrors_and_shadows;
    // Simple level, very shallow water, and optically turbid water whose scatter
    // comes from the top few centimetres reuse the surface shadow directly.
    if level<=1u || path<0.08 || thin*0.12>1. { return w.sun; }
    let share=1.-exp(-max(thin,1e-3)*path);
    // A short jet spans very few shadow texels. A random point
    // in each interval leaves a stippled edge at the lip. Take
    // the middle of each equal share of the returning light.
    let dice=select(pixel_dice(w.uv*frame.viewport.xy),0.5,w.sheet.thickness>0.);
    // Where little light comes from within, nobody sees how its shadow lies.
    let most=select(1.,2.,level>=3u && frame.settings.y>1.5 && w.pixel<0.015);
    let count=i32(clamp(ceil(5.*share),1.,most));
    var sum=0.;
    for(var i=0;i<count;i++) {
        let s=-log(1.-share*(f32(i)+dice)/f32(count))/max(thin,1e-3);
        sum+=unblocked_at(w.p+ray*s,frame.sun.xyz,-ray.y*s);
    }
    return w.sky_open*sum/f32(count);
}
// The bed and a bright object in front of it sometimes share the
// colour filter. Use its centre sample on the wet side of an edge.
fn under_sample(uv:vec2f,surface:f32)->vec3f {
    let p=uv*frame.viewport.xy-0.5;
    let z=textureGather(behind_z,behind_sampler,(floor(p)+1.)*frame.viewport.zw);
    let f=fract(p);
    let row=select(z.wx,z.zy,f.x>=0.5);
    let near=max(max(z.x,z.y),max(z.z,z.w));
    let at=select(uv,(floor(p+0.5)+0.5)*frame.viewport.zw,near>=surface);
    return vec3f(at,select(row.x,row.y,f.y>=0.5));
}
/// March the transmitted ray to the first surface between it and the bed.
/// `steps_max` adapts smoothly with distance and bed visibility.
fn water_reach(w:Water, ray:vec3f, path:f32, level:u32, steps_max:i32)->f32 {
    if level<2u || path<0.025 || w.pixel>0.08 || steps_max<2 { return path; }
    let near=frame.phase.w;
    let steps=min(select(4,8,level>=3u),steps_max);
    let step=path/f32(steps);
    let line=water_line(w.p,ray);
    var before=-near;
    for(var i=1;i<steps;i++) {
        let t=step*f32(i);
        let q=water_point(line,t);
        if q.z<=near || water_visible(q.xy)<=0. { break; }
        let z=behind_depth(q.xy);
        let after=q.z*z-near;
        if after>=0. && (before<0. || after<step*z) {
            let hit=water_cross(line,t-step,t,before,after,3,w.pixel>0.03);
            let h=water_point(line,hit);
            let seen=behind_depth(h.xy);
            let margin=max(0.003,3.*frame.focus.w*frame.viewport.w*h.z);
            if seen>0. && seen<w.z && abs(h.z-near/seen)<margin { return hit; }
        }
        before=after;
    }
    return path;
}
/// A cut exposes the water between it and the opposite wall. Absorb
/// light only inside the pool. The clear side of a breach can have
/// muddy water behind it and the other way round. Use the same sky
/// and direct scattering as for an eye under the surface.
fn water_section(w:Water, ray:vec3f, path:f32, wall:vec3f)->vec3f {
    var through=vec3f(1.);
    var light=vec3f(0.);
    let sun=water_sun();
    let beam=frame.insolation.rgb*(frame.sun.w*frame.deck[7].y*max(frame.sun.y,0.)/sun.y);
    let base=water_medium(0.,0.,0.);
    let phase=depths_lobe(dot(ray,sun));
    let day=water_shaded(w.sky_open);
    // Set distances from the face, independent of what stands behind
    // the tank. Resolve the near cells and widen with distance.
    var start=0.;
    var step=CELL;
    for (var i=0;i<16 && start<path;i++) {
        let stride=min(step,path-start);
        let at=w.p+ray*(start+0.5*stride);
        var pool=pool_at(at.xz);
        if i==0 {
            // The chart filters the drop into the cell just before
            // it. At the entry we still know the actual wet column.
            let level=w.p.y-w.depth+wet_here.bed.w;
            pool.x=max(pool.x,level-frame.eye.y);
            pool.w=max(pool.w,0.);
        }
        let height=pool.x-(at.y-frame.eye.y);
        let wet=saturate(0.5+height/max(0.015,abs(ray.y)*stride))*saturate(1.+pool.w);
        start+=stride;
        step*=1.4;
        if wet<=0. { continue; }
        let over=max(height,0.);
        let here=pool_medium(pool,over);
        let cloud=pool_lit(here,pool,over);
        let down=exp(-here.fade*over)*cloud.left;
        let shade=frame.picture.water_light_in_clouds;
        let diffuse=day*0.31831*water_around(cloud.upward,ray.y)
            *mix(down,exp(-base.fade*over),shade);
        // The direct beam has a forward lobe. Diffuse skylight fills
        // a hemisphere with its mean irradiance divided by 2 pi here.
        let shaft=beam*phase*w.sky_open*exp(-here.lost*over/sun.y);
        let sky=frame.ambient.rgb*0.159155*down;
        let glow=diffuse+(shaft+sky)*(base.lost-base.absorb)/here.lost;
        let clear=exp(-here.lost*(wet*stride));
        light+=through*(1.-clear)*glow;
        through*=clear;
        if dot(through,vec3f(1.))<0.001 { break; }
    }
    return light+wall*through;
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
    let jet=w.sheet.thickness>0.;
    let ripples=water_ripples(w);
    let g=water_g-grad/max(1.,slope)*rise+ripples.slope;
    var surface=normalize(vec3f(-g.x,1.,-g.y));
    if jet { surface=sheet_normal(w.n,ripples.slope); }
    let n=normalize(surface+v*max(0.,0.001-dot(v,surface)));
    let geo_var=w.geo_var;
    let nv=clamp(dot(v,n),0.,1.);
    let ray=select(refract(-v,n,1./1.333),-v,w.cut);
    let cosine=max(0.06,-dot(ray,w.bed));
    var path=clamp(d*max(0.05,w.bed.y)/cosine,0.,d*5.);
    if w.cut {
        // An open cross-section has no glass or reflecting free
        // surface. Follow the sight line until it reaches solid matter.
        let z=behind_depth(uv);
        path=min(length(unproject(uv,max(z,1e-8))-w.p),d/max(-ray.y,0.01));
    } else if jet {
        path=w.sheet.thickness/max(-dot(ray,n),0.1);
    }
    let level=frame.picture.water_mirrors_and_shadows;
    let hit_bed=w.p+ray*path;
    let bed_dx=dpdx(hit_bed);
    let bed_dy=dpdy(hit_bed);
    let var_uc=ripples.hidden_uc+vec2f(0.5*geo_var);
    let view_var=water_view_variance(v,var_uc);
    let cone_tot=var_uc+ripples.cone_var_uc;
    let fresnel=water_mirrors(nv,view_var.x);
    // Keep the coverage lift out of mirror rays so grazing pools reflect the bank below the rim.
    let mirror_p=vec3f(w.p.x,w.p.y-w.lift,w.p.z);
    let mirror_v=normalize(frame.eye.xyz-mirror_p);
    let reflect_env=water_reflect_cone(n,reflect(-mirror_v,n),mirror_v,cone_tot);
    var foam=vec4f(0.);
    if w.foam>0.002 || w.air>1e-4 || w.sheet.air>1e-4 { foam=water_foam(w); }
    // Geometric particle cross section per unit liquid volume, 3φ/(2D).
    // The three representative diameters agree with the transport model.
    let cross_section=w.silt*1.5/vec3f(0.00025,0.000056,0.000008);
    let mineral=dot(cross_section,vec3f(1.));
    // Bubbles make it milky, and a wash for as long as they rise.
    let bubbles=max(water_bubbles(w),0.25*w.sheet.air);
    let air=1.5*bubbles/BUBBLE_M+water_milk(w)/max(d,0.01);
    let pigment=dot(cross_section,GRAINS_PALE)/max(1e-7,mineral);
    let body=water_medium(mineral,pigment,air);
    let lake=water_medium(0.,0.,0.);
    let stand=select(water_stands(w.p,d,w.pixel,w.soil,w.paved),1.,w.cut || jet);
    let d_eff=select(d*stand,w.sheet.thickness,jet);
    // Silt fills the whole depth, and bubbles its upper part.
    let bubbly=0.232*air/max(body.turn,1e-6);
    let deep=mix(d_eff,min(d_eff,BUBBLES_DEEP_M),bubbly);
    let cloud=water_cloud(body.turn*d_eff,lake.absorb*deep+(body.absorb-lake.absorb)*d_eff);
    // True share of the pixel coming from below vs reflected above (including
    // downward reflected rays that refract back into the water via `open < 1`).
    let foam_vis=select(1.-foam.x,1.,w.cut || jet);
    let foam_fade=smoothstep(0.005,0.02,foam_vis);
    let mirror_share=fresnel*reflect_env.open;
    let under_vis=select(foam_vis*(1.-mirror_share),1.,w.cut || jet);
    let under_fade=smoothstep(0.005,0.025,under_vis);
    let ext=body.absorb+body.bb;
    let cloud_max=max(cloud.left.x,max(cloud.left.y,cloud.left.z));
    let ext_min=min(ext.x,min(ext.y,ext.z))*stand
        +min(body.fade.x,min(body.fade.y,body.fade.z))*min(max(-ray.y,0.),d_eff/max(path,1e-4));
    // Cap underwater obstacle march to the distance where turbidity/absorption hides anything behind it.
    let reach_budget=5.2+log(max(cloud_max*cloud_max*under_vis,1e-6));
    let reach_cap=clamp(reach_budget/max(ext_min,0.01),0.,path);
    var reach=path;
    if !w.cut && !jet && under_fade>0. && reach_cap>=0.025 {
        let reach_steps=i32(round(mix(8.,3.,smoothstep(0.012,0.065,w.pixel))));
        let found=water_reach(w,ray,reach_cap,level,reach_steps);
        if found<reach_cap-1e-4 { reach=found; }
    }
    let q=water_project(w.p+ray*reach);
    let lookup=q.xy;
    let refr_px=max(length(dpdx(lookup)*frame.viewport.xy),length(dpdy(lookup)*frame.viewport.xy));
    let hit_submerged=reach<path-1e-4;
    let bed_path_att=exp(-body.fade*clamp(w.p.y-hit_bed.y,0.,d_eff))*exp(-ext*(path*stand))*cloud.left*cloud.left;
    let bed_vis=max(bed_path_att.x,max(bed_path_att.y,bed_path_att.z))*under_vis;
    let bed_fade=select(smoothstep(0.003,0.018,bed_vis),1.,w.cut || jet || hit_submerged);
    // Snell refraction spread across the underwater bed (1 - 1/n_water ≈ 0.25).
    let bed_cone=0.25*path*sqrt(max(cone_tot.x+cone_tot.y,0.));
    var l=path;
    var bottom=hit_bed;
    var under=vec3f(0.);
    var visible=0.;
    var z=0.;
    if w.cut || jet {
        let at=select(uv,lookup,jet);
        visible=1.;
        z=under_sample(at,w.z).z;
        under=water_radiance(at,hit_bed);
    } else if under_fade>0. && bed_fade>0. {
        let sample=under_sample(lookup,w.z);
        z=sample.z;
        if q.z>frame.phase.w && z>0. && z<w.z && water_visible(lookup)>0. {
            let hit=unproject(lookup,z);
            let along=dot(hit-w.p,ray);
            let miss=length(hit-w.p-ray*along);
            let tolerance=max(2.*q.z*frame.focus.w*frame.viewport.w,0.02*reach);
            if along>0. && dot(w.p-hit,n)>0. && miss<tolerance {
                visible=water_visible(lookup);
                under=water_radiance(sample.xy,hit);
                l=mix(path,along,visible);
                bottom=mix(hit_bed,hit,visible);
            }
        }
        // An occlusion or the edge of the frame hides the refracted bed. Rebuild
        // its material at the ray endpoint. The straight view through this pixel
        // would put a second copy of submerged objects at an unrelated angle.
        if visible<1. {
            let floor=bed_at_wide(hit_bed,bed_dx,bed_dy,max(w.pixel,bed_cone));
            under=mix(floor,under,visible);
        }
        under*=bed_fade*under_fade;
    }
    if w.cut && pool_known(w.p.xz)>0. {
        let murk=water_clouds(w,n);
        return water_section(w,ray,path,under)*murk.a+murk.rgb;
    }
    let l_eff=l*stand;
    // On the way down to the bed, and from there to the eye (absorption plus background
    // backscattering extinction so turbid glacial flour and muddy water obscure the bed
    // continuously as depth grows with zero hard bed-to-reflection edge).
    let trans=exp(-ext*l_eff);
    let att=exp(-body.fade*clamp(w.p.y-bottom.y,0.,d_eff))*trans*cloud.left*cloud.left;
    let seen_under=max(att.x,max(att.y,att.z))*under_vis;
    // Light that a cloud or a curved wavy lens takes from the picture of the bed
    // still comes through it from nearby; filter refracted `behind` samples when
    // waves minify the bed beyond one pixel so underwater stones never speckle.
    let veiled=1.-exp(-body.veil*l_eff);
    let refr_blur=select(0.,smoothstep(1.3,3.5,max(refr_px,bed_cone/max(w.pixel,1e-4))),level>=3u && visible>0.05);
    let blur_share=max(veiled,0.85*refr_blur)*smoothstep(0.012,0.05,seen_under);
    let wide=max(select(0.,0.5*l_eff/w.pixel,veiled>0.02),min(0.6*max(refr_px,bed_cone/max(w.pixel,1e-4)),5.));
    if visible>0. && blur_share>0.02 && wide>1.2 {
        var sum=under;
        var taps=1.;
        for(var i=1;i<=6;i++) {
            let turn=2.39996*f32(i);
            let at=lookup+wide*sqrt(f32(i)*(1./6.))*vec2f(cos(turn),sin(turn))*frame.viewport.zw;
            let pick=under_sample(at,w.z);
            let there=pick.z;
            if there>0. && there<w.z && water_visible(at)>0. && abs(1.-z/there)*q.z<max(0.02,0.1*l) {
                sum+=behind_at(pick.xy); taps+=1.;
            }
        }
        under=mix(under,sum/taps,visible*blur_share);
    }
    under*=att;
    let sky=sky_irradiance(w.p,vec3f(0.,1.,0.),n,9u);
    var top=normalize(surface-vec3f(foam.y,0.,foam.z));
    if jet { top=sheet_normal(surface,foam.yz); }
    let local_w=local_lights_water(w.p,n,top,v,2.*ripples.hidden+geo_var);
    var through=vec3f(0.);
    if foam_fade>0. {
        // On the side of a fall even a ray tilted up goes deeper
        // into the water. Measure that depth into the local face.
        let inward=select(-ray.y,-dot(ray,n),jet);
        let thin=dot(body.absorb+body.fade*inward,vec3f(0.3,0.5,0.2))+body.turn;
        let inscatter=water_out(body.shine*(1.-trans)*(1.-cloud.sent)+cloud.sent);
        let scatter_vis=max(inscatter.x,max(inscatter.y,inscatter.z))*under_vis;
        var sunlit=w.sun;
        if scatter_vis>0.003 { sunlit=water_sunlit(w,ray,l,thin); }
        let inside=sky+frame.sun.w*frame.insolation.xyz*(max(frame.sun.y,0.)*sunlit)+local_w.diffuse;
        let clouds=water_clouds(w,n);
        through=(under+inscatter*inside*0.31831)*clouds.a+clouds.rgb;
        through*=foam_fade;
    }
    // Beyond the chart only the near column is known.
    if w.cut { return through; }
    let mirror_vis=foam_vis*reflect_env.open;
    let reflected=water_reflect_vis(mirror_p,n,reflect_env,w.pixel,through,mirror_vis);
    // water_stands already measures the exposed area between grains.
    // Only filter the crossing of the waterline within this pixel.
    let coverage=smoothstep(1e-5,1e-5+max(1e-5,w.edge*0.75),d)*stand;
    var whole=mix(through,reflected,fresnel)+water_glint_aniso(w,n,var_uc+ripples.cone_var_uc)+local_w.glint;
    if foam.x>0.001 {
        // Light meets some 4 mm of the water in its films before it comes back, by
        // assumption, and takes the colour of the silt in there.
        let sun=frame.sun.w*frame.insolation.xyz*w.sun;
        let white=mix(FOAM_WHITE.x,FOAM_WHITE.y,foam.w)*0.31831*water_tint(w.silt,0.004)*(sky+sun*max(dot(top,frame.sun.xyz),0.)+local_w.foam);
        whole=mix(whole,white,foam.x);
    }
    if coverage>=1. { return whole; }
    let z0=behind_depth(uv);
    let dry=water_radiance(uv,unproject(uv,max(z0,1e-8)));
    return mix(dry,whole,coverage);
}
