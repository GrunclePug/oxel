// What hooks for water have in common: finding things in the picture behind a
// surface, ripples and foam. Distances are in metres. Native reversed Z. Only
// the exact far clear value (zero) is sky.
fn water_project(p:vec3f) -> vec3f {
    let q = frame.view_proj*vec4f(p,1.);
    return vec3f(q.xy/max(1e-5,q.w)*vec2f(0.5,-0.5)+0.5,q.w);
}

fn water_visible(uv:vec2f) -> f32 {
    let edge=min(uv,vec2f(1.)-uv);
    return smoothstep(0.,3.,min(edge.x*frame.viewport.x,edge.y*frame.viewport.y));
}

// Remove the eye-to-object atmosphere already present in the opaque
// pass. The host applies atmosphere once to the composite at the surface.
fn water_clears(seen:vec3f,point:vec3f) -> vec3f {
    let air=air_before(point-frame.eye.xyz);
    return max(vec3f(0.),(seen-air.light)/max(air.through,vec3f(0.04)));
}
fn water_radiance(uv:vec2f,point:vec3f) -> vec3f { return water_clears(behind_at(uv),point); }

/// How much rougher gusts make water in some places than in others: patches some 4 to 40 m
/// wide that come and go, dark where they mirror what is higher up.
fn water_gusts(p:vec3f)->f32 {
    let leg=p-frame.eye.xyz;
    let pixel=dot(leg,leg)*frame.focus.w*frame.viewport.w/max(abs(leg.y),0.1);
    var sum=0.;
    for(var k=5;k<=8;k++) {
        let seen=smoothstep(0.5,2.,CELL*exp2(f32(k))/pixel);
        if seen>0. { sum+=seen*noise_at(vec3f(p.x,0.,p.z),k,vec3f(0.,0.04*frame.settings.z,9.)).w; }
    }
    return exp(0.35*sum);
}
/// Fast monotonic Gaussian CDF approximation Phi(u) = 0.5 * (1 + erf(u / sqrt(2))).
fn water_phi(u:f32)->f32 {
    return 0.5+0.5*tanh(u*(0.79788456+0.0356774*u*u));
}
/// True open sky above a skyline (rejects 1-2 px gaps between distant pine branches).
fn water_open_sky(x:f32, y:f32)->bool {
    if behind_depth(vec2f(x,y))>0. { return false; }
    let d=frame.viewport.w;
    if y>3.*d && behind_depth(vec2f(x,y-3.*d))>0. { return false; }
    if y>6.*d && behind_depth(vec2f(x,y-6.*d))>0. { return false; }
    return true;
}
/// What the picture shows of a point that water mirrors, `smear` metres up and down of it:
/// clear solid radiance in `rgb` and the sky share in `a`.
fn water_smeared(h:vec3f,point:vec3f,smear:f32,horiz:f32,clip_xy:vec2f,fast:bool)->vec4f {
    // In a gap one sees the sky.
    let solid=behind_depth(h.xy)>0.;
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let full_tall=smear*0.5*length(row)/max(h.z,1e-4);
    // Keep color-averaging taps compact so discrete taps never skip across a skyline and
    // paint ghost rings; use full `tall_sky` for the analytic Gaussian skyline CDF.
    var tall_col=min(full_tall,select(0.032,0.055,h.z>20.));
    let tall_sky=min(max(full_tall,select(0.,3.*frame.viewport.w,h.z>30.)),0.14);
    let col=vec3f(frame.view_proj[0].x,frame.view_proj[1].x,frame.view_proj[2].x);
    let wide=min(horiz*0.5*length(col)/max(h.z,1e-4),select(0.014,0.022,h.z>20.));
    if h.z>30. { tall_col=max(tall_col,3.*frame.viewport.w); }
    if tall_sky<1.5*frame.viewport.w {
        if solid { return vec4f(water_radiance(h.xy,point),0.); }
        return vec4f(0.,0.,0.,1.);
    }
    let half_taps=select(3,2,fast);
    let step_u=select(0.45,0.65,fast);
    let jitter=(pixel_dice(clip_xy)-0.5)*select(0.4,0.,fast);
    var sum=vec4f(0.);
    var open_w=0.;
    var seen_solid=false;
    for(var k=-half_taps;k<=half_taps;k++) {
        let u=step_u*(f32(k)+jitter);
        let w=exp(-0.5*u*u);
        let dx=1.4142135*wide*sin(2.39996*f32(k)+6.2831853*pixel_dice(clip_xy+vec2f(17.,31.)));
        let at=vec2f(clamp(h.x+dx,frame.viewport.z,1.-frame.viewport.z),clamp(h.y+tall_col*u,frame.viewport.w,1.-frame.viewport.w));
        let z=behind_depth(at);
        let is_sky=z<=0. && at.y>0.;
        if is_sky {
            if !(seen_solid && h.z>25.) && (h.z<=25. || water_open_sky(at.x,at.y)) { open_w+=w; }
        } else {
            seen_solid=true;
            let there=z*h.z/frame.phase.w;
            if z>0. && there>0.55 && there<1.8 && water_visible(at)>0.5 { sum+=vec4f(behind_at(at)*w,w); }
        }
    }
    if sum.w<1e-4 { return vec4f(0.,0.,0.,1.); }
    // About as much haze lies before all of them.
    let clear=water_clears(sum.rgb/sum.w,unproject(h.xy,frame.phase.w/h.z));
    var sky_share=open_w/(sum.w+open_w);
    // Analytic Gaussian skyline CDF along the central column over the full angular cone `tall_sky`.
    // Monotonic and C^1 continuous with the near-miss cone so no multi-skyline rings can form.
    if tall_sky>2.*frame.viewport.w && solid {
        let probes=vec4f(0.35,0.8,1.4,2.2);
        var sky_u=-1.;
        var solid_u=0.;
        for(var m=0;m<4;m++) {
            let pu=probes[m];
            let py=h.y-tall_sky*pu;
            if py<=frame.viewport.w { break; }
            if water_open_sky(h.x,py) {
                sky_u=pu;
                break;
            }
            solid_u=pu;
        }
        if sky_u>0. {
            var lo=solid_u;
            var hi=sky_u;
            let bisects=select(3,2,fast);
            for(var b=0;b<bisects;b++) {
                let mid=0.5*(lo+hi);
                let py=clamp(h.y-tall_sky*mid,frame.viewport.w,1.-frame.viewport.w);
                if water_open_sky(h.x,py) { hi=mid; } else { lo=mid; }
            }
            let edge_u=0.5*(lo+hi);
            // Distance above `h.y` to sky in units of sigma (`tall_sky`): solid fills [-inf, edge_u].
            sky_share=1.-water_phi(edge_u);
        }
    }
    return vec4f(clear,sky_share);
}
/// Where the picture shows what is so far along a mirrored ray. Far land goes on beyond both
/// sides of the picture as if folded over there, or its mirror image would end in a straight
/// line.
fn water_beside(uv:vec2f)->vec2f {
    let rim=3.5*frame.viewport.z;
    return vec2f(clamp(1.-abs(1.-abs(uv.x)),rim,1.-rim),uv.y);
}
/// Depth of what a mirrored ray may meet there, `far` metres on its way. Beyond the reach of
/// single steps check the center first and probe four neighbours only if it falls in a gap,
/// so distant trees do not tear while keeping solid land to a single fetch.
fn water_meets(uv:vec2f,far:f32)->f32 {
    if far<16. { return select(0.,behind_depth(uv),water_visible(uv)>0.); }
    let at=water_beside(uv);
    let center=behind_depth(at);
    if center>0. { return center; }
    var nearest=0.;
    let off=2.*frame.viewport.zw;
    for(var i=0;i<4;i++) {
        let s=select(-1.,1.,(i&1)==0);
        let d=select(vec2f(0.,s*off.y),vec2f(s*off.x,0.),i<2);
        let z=behind_depth(at+d);
        if z*30.<frame.phase.w { nearest=max(nearest,z); }
    }
    return nearest;
}
/// The sky that water at `p` mirrors along a ray. `hidden` already incorporates local
/// wind gusts, streaks, and lee from `water_ripples`.
fn water_sky(p:vec3f,ray:vec3f,hidden:f32,spread:f32,fast:bool)->vec3f {
    let h=water_project(p+ray*2e4);
    let at=water_beside(h.xy);
    // Of the sun there is `water_glint`.
    let sun=smoothstep(0.9990,0.9997,dot(ray,frame.solar.xyz));
    let there=select(0.,smoothstep(0.,0.08,at.y)*(1.-sun),h.z>frame.phase.w && at.y<1. && behind_depth(at)<=0.);
    var fallback=vec3f(0.);
    if there<1. {
        // Keep calm and light-wind sky reflections crisp enough to reveal Kelvin wake
        // crests and wave facets without coarse mip folds; widen smoothly with true slope variance.
        if !fast && hidden<2e-4 {
            fallback=sky_on_water(p,ray,hidden,1.);
        } else {
            let cloud_wide=max(1.85*sqrt(hidden),select(0.025,0.045,fast));
            let leaned=water_leans(ray,min(hidden,0.025));
            fallback=sky_smeared(p,leaned,cloud_wide);
        }
    }
    if there<=0. { return fallback; }
    // As in `water_smeared`.
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let tall=min(max(spread*0.5*length(row),3.*frame.viewport.w),0.12);
    var sum=vec4f(behind_at(at),1.);
    for(var k=-1;k<=1;k+=2) {
        let q=at+vec2f(0.,0.8*tall*f32(k));
        if q.y>0. && q.y<1. && behind_depth(q)<=0. { sum+=vec4f(behind_at(q),1.); }
    }
    let seen=sum.rgb/sum.w;
    if there>=1. { return seen; }
    return mix(fallback,seen,there);
}
/// Fast sky-only reflection for `WaterLook::Simple`: screen-space sky if visible, else analytic sky.
fn water_sky_simple(p:vec3f,ray:vec3f)->vec3f {
    let h=water_project(p+ray*2e4);
    let at=water_beside(h.xy);
    let sun=smoothstep(0.9990,0.9997,dot(ray,frame.solar.xyz));
    let there=select(0.,smoothstep(0.,0.08,at.y)*(1.-sun),h.z>frame.phase.w && at.y<1. && behind_depth(at)<=0.);
    if there>=1. { return behind_at(at); }
    let base=mix(style_sky(ray),frame.cloud.rgb*0.31831,0.5*frame.deck[1].x*smoothstep(0.,0.25,ray.y));
    if there<=0. { return base; }
    return mix(base,behind_at(at),there);
}
/// Project anisotropic wind-frame slope variance `var_uc` (`[along, across]`) onto the
/// incidence plane (`x`, vertical mirror smear) and transverse plane (`y`, horizontal smear).
fn water_view_variance(view:vec3f, var_uc:vec2f)->vec2f {
    let flat_v=view.xz;
    let len_v=length(flat_v);
    let dir_v=select(vec2f(0.,1.),flat_v/max(len_v,1e-6),len_v>1e-4);
    let wind_u=frame.wind_meta[0].zw;
    let has_wind=dot(wind_u,wind_u)>0.5;
    let u_hat=select(vec2f(0.,1.),wind_u,has_wind);
    let c_hat=vec2f(u_hat.y,-u_hat.x);
    let ca=dot(dir_v,u_hat);
    let sa=dot(dir_v,c_hat);
    let c2=ca*ca;
    let s2=sa*sa;
    return vec2f(var_uc.x*c2+var_uc.y*s2, var_uc.x*s2+var_uc.y*c2);
}

// Reverse-Z crossing of the reflected ray and the opaque depth field, integrated over the
// pixel's anisotropic slope cone so ripples stretch and bend the bank smoothly instead of
// switching abruptly between sky and bank.
fn water_reflect_aniso(p:vec3f,n:vec3f,toward:vec3f,view:vec3f,var_uc:vec2f,cone_var_uc:vec2f,w_pixel:f32,clip_xy:vec2f) -> vec3f {
    let view_var=water_view_variance(view,var_uc);
    let cone_view=water_view_variance(view,var_uc+cone_var_uc);
    let blur=frame.picture.water_blur_of_mirrors;
    // Unclamped incidence-plane slope variance (capped only at 0.025 -> ~18 deg half-spread)
    // plus anisotropic per-axis pixel-footprint slope spread of resolved waves.
    let var_par=min(cone_view.x*blur*blur,0.025);
    let var_perp=min(cone_view.y*blur*blur,0.025);
    let spread_v=2.*sqrt(var_par);
    let nv=clamp(dot(view,n),0.05,1.);
    let spread_h=2.*nv*sqrt(var_perp);
    // Keep probe ray leaning modest (<= 2 deg) so grazing rays still reach islands and banks;
    // the full slope cone is integrated smoothly around the skyline by `water_smeared` and below.
    let ray=water_leans(toward,min(var_par,0.0008));
    // On a steep facet a ray may turn back into water. There is no
    // second interface in the opaque capture. Use the visible horizon,
    // excluding the submerged bed and the below-ground sky.
    let above=vec3f(toward.x,max(toward.y,0.),toward.z);
    let environment=above/max(length(above),1e-6);
    let level=frame.picture.water_mirrors_and_shadows;
    if level<=1u || frame.settings.y<=1.5 {
        return water_sky_simple(p,environment);
    }
    let fast=level==2u;
    if ray.y<=0. { return water_sky(p,environment,view_var.x,spread_v,fast); }
    // Start above a fraction of the surface pixel so distant water skips sub-pixel steps.
    var start=0.;
    var end=max(0.04,0.35*w_pixel);
    var weight=0.;
    var sky_weight=0.;
    var color=vec3f(0.);
    var was_front=true;
    var wall_hit=false;
    var wall_color=vec3f(0.);
    let near=frame.phase.w;
    let steps=select(36,20,fast);
    let refine=select(5,3,fast);
    // Full reaches ~1400 m; fast reaches ~250 m.
    for (var j=0; j<steps; j++) {
        let q=water_project(p+ray*end);
        if q.z<=near || water_visible(water_beside(q.xy))<=0. {break;}
        let scene=water_meets(q.xy,end);
        let front=scene*q.z<near;
        if j==0 && !front && scene>0. {
            let at0=water_beside(q.xy);
            let p0=unproject(q.xy,scene);
            if p0.y>=p.y-0.05 && water_visible(at0)>0. {
                wall_hit=true;
                wall_color=water_radiance(at0,p0);
            }
        }
        // A nearer silhouette can mask the ray and then uncover a
        // different surface. Resume the search after every rejection.
        if !front && (was_front || scene*(q.z-(end-start))<=near) {
            var lo=start;
            var hi=end;
            for (var i=0; i<refine; i++) {
                let mid=(lo+hi)*0.5;
                let v=water_project(p+ray*mid);
                let sample_z=water_meets(v.xy,end);
                // After an occlusion, the lower bound can still be
                // behind the nearer object. Enforce the same segment
                // on refinement as on the initial crossing.
                if sample_z*v.z>=near && (was_front || sample_z*(v.z-(end-start))<=near) {
                    hi=mid;
                } else {
                    lo=mid;
                }
            }
            let h=water_project(p+ray*hi);
            let at=water_beside(h.xy);
            let z=water_meets(h.xy,end);
            let sample_p=unproject(h.xy,max(z,1e-9));
            let hit=sample_p-p;
            let along=dot(hit,ray);
            let miss=length(hit-ray*along);
            // Resolve to a few screen pixels and the final depth interval.
            // Suppress jumps at silhouettes and at the finite ray horizon.
            let pixel=h.z*frame.focus.w*frame.viewport.w;
            // Projected pixels cover a longer depth interval on a
            // receding surface. Limit perpendicular error separately.
            let width=2.*(hi-lo)+3.*pixel;
            let err=max(miss,0.5*abs(along-hi));
            // Allow hits right at the foot of a wall or ramp while still rejecting the bed below.
            let above_water=smoothstep(-0.25*pixel,0.25*pixel,min(hit.y,dot(hit,n)));
            let coverage=(1.-smoothstep(0.4*width,width,err))*above_water;
            if z>0. && coverage>0. {
                // Fade the observable radiance only once. A solid
                // surface prevents all further intersections behind it.
                let fade=water_visible(at)*smoothstep(0.,0.05,at.y)*smoothstep(0.,0.04,ray.y);
                let hit_w=(1.-weight)*coverage;
                let smeared=water_smeared(vec3f(at,h.z),sample_p,spread_v*hi,spread_h*hi,clip_xy,fast);
                color+=hit_w*fade*(1.-smeared.a)*smeared.rgb;
                sky_weight+=hit_w*(1.-fade+fade*smeared.a);
                weight+=hit_w;
                if weight>=0.999 {break;}
            }
        }
        was_front=front;
        start=end;
        end+=select(
            select(min(0.05+0.28*end,0.28+0.42*max(0.,end-3.5)),0.08+0.42*end,fast),
            select(0.45*end,0.65*end,fast),
            end>16.
        );
    }
    var miss_w=1.-weight;
    if miss_w>0.001 && wall_hit && !was_front {
        color+=wall_color*miss_w;
        miss_w=0.;
    } else if miss_w>0.001 && spread_v>0.006 && ray.y<2.2*spread_v {
        // Analytic skyline CDF on near-miss: when a ripple tilts the central ray just above a
        // shoreline, tree canopy, or boat hull, locate the top of the bank/hull below `atc.y`
        // by bracketing + bisection and integrate the Gaussian slope cone analytically.
        // Monotonic and C^1-matched to `water_smeared` across the skyline (zero ghost rings).
        let cone_dist=clamp(end,24.,320.);
        let hc=water_project(p+ray*cone_dist);
        let atc=water_beside(hc.xy);
        if hc.z>near && water_visible(atc)>0. && behind_depth(atc)<=0. {
            let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
            let tall_sky=clamp(spread_v*0.5*length(row),2.*frame.viewport.w,0.14);
            let probes=vec4f(0.35,0.8,1.4,2.2);
            var solid_u=-1.;
            var sky_u=0.;
            for (var m=0; m<4; m++) {
                let pu=probes[m];
                let py=atc.y+tall_sky*pu;
                if py>=1.-frame.viewport.w { break; }
                if behind_depth(vec2f(atc.x,py))>0. {
                    solid_u=pu;
                    break;
                }
                sky_u=pu;
            }
            if solid_u>0. {
                var lo=sky_u;
                var hi=solid_u;
                let bisects=select(3,2,fast);
                for (var b=0; b<bisects; b++) {
                    let mid=0.5*(lo+hi);
                    let py=clamp(atc.y+tall_sky*mid,frame.viewport.w,1.-frame.viewport.w);
                    if behind_depth(vec2f(atc.x,py))>0. { hi=mid; } else { lo=mid; }
                }
                let edge_u=0.5*(lo+hi);
                // Sample solid bank radiance slightly inside the silhouette to avoid sky-bleed texels.
                let sample_y=clamp(atc.y+tall_sky*hi+1.5*frame.viewport.w,frame.viewport.w,1.-frame.viewport.w);
                let uv_t=vec2f(atc.x,sample_y);
                let zt=behind_depth(uv_t);
                if zt>0. {
                    let there=unproject(uv_t,zt);
                    let to_t=there-p;
                    let dist_t=length(to_t);
                    if there.y>=p.y-0.06 && dist_t>0.25 {
                        let dir_t=to_t/dist_t;
                        let ray_elev=asin(clamp(ray.y,-1.,1.));
                        let edge_elev=asin(clamp(dir_t.y,-1.,1.));
                        let ang_u=max(ray_elev-edge_elev,0.)/max(spread_v,0.012);
                        let u_eff=max(edge_u,ang_u);
                        let fade_t=water_visible(uv_t)*smoothstep(0.,0.05,uv_t.y)*smoothstep(-0.04,0.12,there.y-p.y);
                        let share=(1.-water_phi(u_eff))*fade_t;
                        if share>1e-4 {
                            // Blend 3 compact solid taps below the silhouette to soften tree texture.
                            var col_s=water_radiance(uv_t,there);
                            var w_s=1.;
                            let step_y=min(0.25*tall_sky,0.012);
                            for (var s=1; s<=2; s++) {
                                let qy=clamp(sample_y+step_y*f32(s),frame.viewport.w,1.-frame.viewport.w);
                                let qz=behind_depth(vec2f(atc.x,qy));
                                if qz>0. && abs(qz-zt)<0.5*zt {
                                    let qp=unproject(vec2f(atc.x,qy),qz);
                                    if qp.y>=p.y-0.06 {
                                        let ws=exp(-0.5*f32(s*s));
                                        col_s+=water_radiance(vec2f(atc.x,qy),qp)*ws;
                                        w_s+=ws;
                                    }
                                }
                            }
                            color+=miss_w*share*(col_s/w_s);
                            sky_weight+=miss_w*(1.-share);
                            miss_w=0.;
                        }
                    }
                }
            }
        }
    } else if miss_w>0.001 && !fast && end>16. {
        // Something before it hid the place where it ends. Then it shows what lies that way,
        // if that is land far off and no sky.
        let h=water_project(p+ray*1000.);
        let at=water_beside(h.xy);
        let z=water_meets(h.xy,1000.);
        if h.z>near && water_visible(at)>0. && z>0. && z*30.<near {
            let there=unproject(h.xy,z);
            let fade=smoothstep(0.,0.05,at.y)*smoothstep(0.,0.04,ray.y)*smoothstep(0.,0.5,there.y-p.y);
            let smeared=water_smeared(vec3f(at,near/z),there,spread_v*near/z,spread_h*near/z,clip_xy,false);
            color+=miss_w*fade*(1.-smeared.a)*smeared.rgb;
            sky_weight+=miss_w*(1.-fade+fade*smeared.a);
            miss_w=0.;
        }
    }
    sky_weight+=miss_w;
    if sky_weight>1e-4 {
        color+=sky_weight*water_sky(p,environment,view_var.x,spread_v,fast);
    }
    // Smooth Gaussian horizon visibility applied continuously across both sides of `toward.y == 0`
    // so grazing wave backs transition into shadowed trough self-reflection without a step at 0.
    let horiz_s=max(spread_v,0.04);
    if toward.y<2.5*horiz_s {
        let clear_share=water_phi(toward.y/horiz_s);
        let trough=0.28*style_sky(normalize(vec3f(environment.x,0.06,environment.z)));
        color=mix(trough,color,clear_share);
    }
    return color;
}

fn water_reflect(p:vec3f,n:vec3f,toward:vec3f,hidden:f32,w_pixel:f32,clip_xy:vec2f) -> vec3f {
    let view=normalize(frame.eye.xyz-p);
    return water_reflect_aniso(p,n,toward,view,vec2f(hidden),vec2f(0.),w_pixel,clip_xy);
}

// Exact unpolarized dielectric reflectance for air to water.
fn water_fresnel(c:f32) -> f32 {
    let eta=1.333;
    let ct=sqrt(max(0.,1.-(1.-c*c)/(eta*eta)));
    let rs=(c-eta*ct)/(c+eta*ct);
    let rp=(eta*c-ct)/(eta*c+ct);
    return (rs*rs+rp*rp)*0.5;
}


/// The same for water with ripples finer than a pixel, whose slopes vary by `variance`
/// along each axis. At a flat angle one sees the sides that lean to the eye, which mirror
/// less (Bruneton, Neyret and Holzschuch 2010).
fn water_mirrors(c:f32,variance:f32)->f32 {
    if variance<1e-5 { return water_fresnel(c); }
    let s=sqrt(variance);
    let rough=0.02+0.98*pow(1.-c,5.*exp(-2.69*s))/(1.+22.7*s*sqrt(s));
    return mix(water_fresnel(c),rough,smoothstep(1e-5,2e-3,variance));
}
/// Exact 8-wave gust field matching `oxel_sky::wind::Flow::GUSTS` (same gusts that move trees).
const GUST_X0=vec4f(0.547e-3,0.158e-3,1.214e-3,-1.389e-3);
const GUST_Z0=vec4f(0.096e-3,-0.894e-3,-0.850e-3,-1.984e-3);
const GUST_X1=vec4f(3.862e-3,-1.399e-3,5.671e-3,-14.541e-3);
const GUST_Z1=vec4f(-0.856e-3,-6.308e-3,-8.902e-3,-9.264e-3);
const GUST_AMP=0.4447;

fn wind_gust_along(xz:vec2f)->f32 {
    let a=sin(6.2831853*(GUST_X0*xz.x+GUST_Z0*xz.y)+frame.wind_gusts[0]);
    let b=sin(6.2831853*(GUST_X1*xz.x+GUST_Z1*xz.y)+frame.wind_gusts[1]);
    return GUST_AMP*(dot(a,vec4f(1.))+dot(b,vec4f(1.)));
}

/// Read one cell of the 32x32 packed u8 upwind lee-shelter grid.
fn wind_lee_cell(x:u32, z:u32)->f32 {
    let idx=z*32u+x;
    let word=frame.lee_grid[idx>>4u][(idx>>2u)&3u];
    return unpack4x8unorm(word)[idx&3u];
}
/// Upwind lee wind-speed transmission in [0.28, 1.0] behind forests, banks, and islands.
fn wind_lee_at(xz:vec2f)->f32 {
    let inv=frame.wind_meta[2].z;
    if inv<=0. { return 1.; }
    let uv=(xz-frame.wind_meta[2].xy)*inv;
    let edge=min(uv,vec2f(1.)-uv);
    let inside=smoothstep(0.,0.06,min(edge.x,edge.y));
    if inside<=0. { return 1.; }
    let g=clamp(uv*32.-0.5,vec2f(0.),vec2f(30.999));
    let i0=vec2u(floor(g));
    let i1=min(i0+vec2u(1u),vec2u(31u));
    let f=fract(g);
    let a=mix(wind_lee_cell(i0.x,i0.y),wind_lee_cell(i1.x,i0.y),f.x);
    let b=mix(wind_lee_cell(i0.x,i1.y),wind_lee_cell(i1.x,i1.y),f.x);
    return mix(1.,mix(a,b,f.y),inside);
}

/// Elongated boundary-layer wind streaks ("cat's paws") aligned with the mean wind.
/// Evaluated at fixed world scale (view-independent) so total local slope variance stays
/// strictly invariant across viewing distance.
fn wind_streaks(xz:vec2f)->f32 {
    let dir=frame.wind_meta[0].zw;
    let cross_w=vec2f(dir.y,-dir.x);
    let world_xz=coarse(vec3f(xz.x,0.,xz.y)).xz;
    let u=dot(world_xz,dir)-frame.wind_meta[3].x;
    let c=dot(world_xz,cross_w);
    let s1=textureSampleLevel(noise_volume,pack_sampler,(vec3f(c*(1./14.),0.,u*(1./70.))+vec3f(3.1,0.,11.7))*(1./32.),0.).w;
    let s2=textureSampleLevel(noise_volume,pack_sampler,(vec3f(c*(1./36.),0.,u*(1./180.))+vec3f(17.3,0.,5.2))*(1./32.),0.).w;
    return 0.55*s1+0.45*s2;
}

/// Resolved physical wind-wave elevation (m) matching `oxel_sea::wind_sea::WindSea::eval`,
/// unscaled by artistic shading controls and attenuated only on coarser LOD mesh rings
/// (at finest `vertex_step = CELL = 0.140625 m`, all waves >= `CUTOFF_WAVELENGTH_M = 0.30 m`
/// exceed the 2-cell Nyquist limit).
fn wind_wave_height(xz:vec2f, depth:f32, vertex_step:f32)->f32 {
    let count=u32(frame.wind_meta[1].x+0.5);
    if count==0u || depth<=1e-4 { return 0.; }
    let lee=wind_lee_at(xz);
    let gust_factor=clamp(1.+0.35*wind_gust_along(xz),0.35,1.75);
    let gust_wave=clamp(1.+0.25*(gust_factor-1.),0.55,1.45);
    let env=lee*gust_wave*smoothstep(0.,0.08,depth);
    var eta=0.;
    for(var i=0u;i<count;i++) {
        let w=frame.wind_waves[i];
        let k=length(w.xy);
        let lambda=6.2831853/max(k,1e-6);
        let mesh_ok=smoothstep(2.0,4.0,lambda/max(vertex_step,0.01));
        if mesh_ok<=0. { continue; }
        let a=w.z*env*tanh(k*depth)*mesh_ok;
        eta+=a*cos(dot(w.xy,xz)+w.w);
    }
    let cap=0.35*depth;
    return clamp(eta,-cap,cap);
}

struct Ripples {
    slope:vec2f,       // resolved surface slope (d eta / dx, d eta / dz)
    hidden_uc:vec2f,   // anisotropic unresolved slope variance [along_wind, cross_wind]
    hidden:f32,        // isotropic mean unresolved slope variance
    cone_var_uc:vec2f, // anisotropic pixel-footprint slope variance of resolved waves
}
/// How steep the wind makes caustic ripples on the periodic 9 m underwater net.
fn ripple_wind()->f32 {
    let u=max(frame.wind_meta[0].x,length(vec2f(frame.falls[7].w,frame.falls[8].w)));
    return sqrt((0.003*smoothstep(0.,1.5,u)+0.00512*u)*(1./0.0184));
}
/// Height of ripples of octave `k` for the periodic underwater caustic net and swift currents.
fn ripple_height(k:i32, speed:f32)->f32 {
    return (0.011*frame.picture.water_ripples*ripple_wind()+0.05*smoothstep(0.1,2.,speed))*exp2(0.22*f32(k));
}
/// Phase-continuous drift distance (m) of ripple octave `k` (`-3..=1`) under the place's gravity.
fn ripple_way(k:i32)->vec2f {
    switch k {
        case -3: { return frame.ripples[0].xy; }
        case -2: { return frame.ripples[0].zw; }
        case -1: { return frame.ripples[1].xy; }
        case 0: { return frame.ripples[1].zw; }
        default: { return frame.ripples[2].xy; }
    }
}
/// Slope and height of periodic caustic/current ripples.
fn ripple_at(q:vec3f, k:i32)->vec4f {
    let l=CELL*exp2(f32(k));
    let way=ripple_way(k);
    let turn=vec2f(0.87758,0.47943);
    let a=way*turn.x+vec2f(-way.y,way.x)*turn.y;
    let b=way*turn.x-vec2f(-way.y,way.x)*turn.y;
    let shift=vec3f(7.*f32(k+5),0.,3.);
    return 0.70711*(textureSampleLevel(noise_volume,pack_sampler,(vec3f(q.x-a.x,0.,q.z-a.y)/l+shift)*(1./32.),0.)
        +textureSampleLevel(noise_volume,pack_sampler,(vec3f(q.x-b.x,0.37,q.z-b.y)/l+shift.zyx+vec3f(0.,11.,0.))*(1./32.),0.));
}
const RIPPLE_PERIOD=1.6;
/// Variance of the slope of `noise_at` along one axis, over that of its height.
const NOISE_STEEP=6.7;
/// Unified fetch-limited wind waves (`WindSea`) and exact anisotropic Cox–Munk (1954)
/// slope-variance bookkeeping: every wave with wavelength >= CUTOFF_WAVELENGTH_M matches
/// what lifts boats, and all unresolved / sub-cutoff slope variance is conserved across
/// every viewing distance.
fn water_ripples(w:Water)->Ripples {
    let calm=smoothstep(0.0008,0.018,w.depth);
    let pixel=max(w.pixel,0.85*max(length(w.steps[0]),length(w.steps[1])));
    let r=frame.picture.water_ripples;
    let u10=frame.wind_meta[0].x;
    let ramp=frame.wind_meta[0].y;
    let dir=frame.wind_meta[0].zw;
    let cross_w=vec2f(dir.y,-dir.x);
    let count=u32(frame.wind_meta[1].x+0.5);

    var slope=vec2f(0.);
    var full_res=vec2f(0.);
    var drawn_var=vec2f(0.);
    var cone_var_uc=vec2f(0.);
    var hidden_uc=vec2f((1.-calm)*0.005);

    if (u10>1e-4 || count>0u) && r>0. && calm>0. {
        let lee=wind_lee_at(w.p.xz);
        let g_along=wind_gust_along(w.p.xz);
        let streaks=wind_streaks(w.p.xz);
        let gust_wind=clamp(1.+0.35*g_along+0.25*streaks,0.22,1.85);
        let gust_wave=clamp(1.+0.25*(clamp(1.+0.35*g_along,0.35,1.75)-1.),0.55,1.45);
        let u_eff=u10*lee*gust_wind;
        // Clean-surface Cox & Munk (1954) anisotropic slope variance [along, across].
        let cm_u=3.16e-3*u_eff*ramp*calm*r*r;
        let cm_c=(0.003*smoothstep(0.,3.5,u_eff)+1.92e-3*u_eff)*ramp*calm*r*r;
        let shallow_fade=smoothstep(0.,0.08,w.depth);
        let env=lee*gust_wave*r*shallow_fade;
        for(var i=0u;i<count;i++) {
            let c=frame.wind_waves[i];
            let k=length(c.xy);
            let a=c.z*env*tanh(k*w.depth);
            let ku=dot(c.xy,dir);
            let kc=dot(c.xy,cross_w);
            let v_uc=0.5*a*a*vec2f(ku*ku,kc*kc);
            // Directional Nyquist filter along each wave's own propagation axis so cross-wind
            // and oblique trains stay crisp at grazing angles while along-view waves smoothly
            // transfer their variance into `hidden_uc` before aliasing.
            let dpx=dot(c.xy,w.steps[0]);
            let dpy=dot(c.xy,w.steps[1]);
            let phase_step=sqrt(dpx*dpx+dpy*dpy);
            let seen=smoothstep(2.2,5.5,6.2831853/max(phase_step,1e-6));
            let s2=seen*seen;
            full_res+=v_uc;
            drawn_var+=s2*v_uc;
            if seen>0. {
                let ds=-seen*a*sin(dot(c.xy,w.p.xz)+c.w);
                slope+=ds*c.xy;
                // Anisotropic per-axis slope variation of this resolved wave across one pixel.
                let kp=min(phase_step,2.5);
                cone_var_uc+=(1./12.)*kp*kp*s2*v_uc;
            }
        }
        // Exact view-independent conservation: drawn_var + wind_hidden_uc == max(cm, full_res).
        let total_uc=max(vec2f(cm_u,cm_c),full_res);
        hidden_uc+=max(total_uc-drawn_var,vec2f(0.));
    }

    // Current-driven turbulence ripples only where water flows swiftly (rivers, rapids, fords).
    let pace=length(w.flow);
    if pace>0.1 && calm>0. {
        let speed=min(pace,4.);
        let cur=0.05*smoothstep(0.1,2.,speed)*calm;
        let phase=fract(frame.settings.z*(1./RIPPLE_PERIOD));
        let first=1.-abs(2.*phase-1.);
        let shares=vec2f(first,1.-first);
        for(var k=-3;k<=0;k++) {
            let l=CELL*exp2(f32(k));
            let rough=cur*exp2(0.22*f32(k))*smoothstep(0.,2.5*l,w.depth+0.02);
            let seen=smoothstep(2.,7.,l/pixel);
            hidden_uc+=vec2f(NOISE_STEEP*rough*rough*(1.-seen*seen));
            if seen<=0. { continue; }
            let apart=smoothstep(0.15,0.7,pace*0.5*RIPPLE_PERIOD/l);
            let keep=inverseSqrt(mix(1.,dot(shares,shares),apart));
            for(var i=0;i<2;i++) {
                let gone=(fract(phase+0.5*f32(i))-0.5)*RIPPLE_PERIOD;
                let carried=w.p-vec3f(w.flow.x,0.,w.flow.y)*gone;
                slope+=shares[i]*keep*seen*rough*ripple_at(fine(carried),k).xz;
            }
        }
    }

    let rings=drops_ring(w.p,w.depth,w.pixel);
    slope+=rings.slope;
    hidden_uc+=vec2f(rings.hidden);
    return Ripples(slope,hidden_uc,0.5*(hidden_uc.x+hidden_uc.y),cone_var_uc);
}
/// Rain leaves less water on the ground than its crumbs are high, by this much as on
/// fields that nobody tills (Zobeck and Onstad 1987).
const CRUMBS_M=0.006;
/// Share of the ground that shallow water hides: what fills the hollows of the ground's
/// sub-cell relief between vertices, from a quarter metre wide down to a centimetre.
/// On loose soil and sand this breaks up the cell-grid shoreline into organic contours;
/// on paved asphalt it activates only in rain.
fn water_stands(p:vec3f, depth:f32, pixel:f32, soil:f32, paved:f32)->f32 {
    let rain_crumbs=CRUMBS_M*frame.weather[2].z;
    let shore_crumbs=0.008*soil*(1.-paved);
    let crumbs=max(rain_crumbs,shore_crumbs);
    if crumbs<=1e-5 { return 1.; }
    let over=depth/crumbs;
    if over>3. { return 1.; }
    let share=1.-exp(-1.73*over);
    var n=0.;
    var known=0.;
    for(var k=1;k>=-4;k--) {
        let a=exp2(0.8*f32(k-1));
        let seen=smoothstep(0.7,1.6,CELL*exp2(f32(k))/pixel);
        if seen>0. { n+=a*seen*noise_at(vec3f(p.x,0.,p.z),k,vec3f(0.)).w; }
        known+=a*a*seen*seen;
    }
    const ALL=1.4903;
    known/=ALL;
    let level=0.6*log(max(share,1e-4)/max(1.-share,1e-4));
    let soft=mix(0.12,0.72,shore_crumbs/crumbs);
    let shore=smoothstep(-soft,soft,level-n/sqrt(ALL));
    return mix(share,shore,known);
}
/// Seconds in which one sees a ring, by assumption, and how fast it grows: the
/// slowest that waves on water go is 0.23 m/s.
const RING_S=0.375;
const RING_MPS=0.25;
/// From crest to crest of its two or three waves, m, and their steepest slope.
const RING_M=0.02;
const RING_STEEP=0.35;
/// Rings in the rain on water of some depth, and the variance of slopes along one axis
/// of those too fine to see.
/// Where water with slope variance `variance` looks on average: higher up at grazing angles.
fn water_leans(ray:vec3f,variance:f32)->vec3f {
    let up=max(ray.y,0.);
    return normalize(vec3f(ray.x,sqrt(up*up+1.5*variance),ray.z));
}
fn drops_ring(p:vec3f, depth:f32, pixel:f32)->Ripples {
    var out=Ripples(vec2f(0.),vec2f(0.),0.,vec2f(0.));
    let rate=drops_land();
    if rate<=0. || fall_misses(p-frame.eye.xyz,frame.falls[2].w) { return out; }
    // A film as thin as the drops has no waves.
    let free=smoothstep(0.0005,0.003,depth);
    let g_root=clamp(frame.ripples[2].w,0.35,2.5);
    let ring_m=RING_M/g_root;
    let ring_mps=RING_MPS*sqrt(g_root);
    let seen=smoothstep(1.4,3.5,ring_m/pixel);
    const LAYERS=4;
    let odds=rate*DROPS_CELL*DROPS_CELL*RING_S/f32(LAYERS);
    if seen>0. {
        let q=fine(p).xz;
        let base=floor(q/DROPS_CELL-0.5);
        let spread=0.014/g_root;
        let reach=0.035/g_root;
        for(var layer=0;layer<LAYERS;layer++) { for(var k=0;k<4;k++) {
            let drop=drop_lands(base+vec2f(f32(k&1),f32(k>>1u)),u32(layer),RING_S,odds);
            if drop.w>=1. { continue; }
            let off=q-drop.xy;
            let r=length(off);
            let x=r-ring_mps*RING_S*drop.z;
            if abs(x)>reach { continue; }
            let left=1.-drop.z;
            let steep=RING_STEEP*left*sqrt(left)*smoothstep(0.,0.06,drop.z)*exp(-x*x/(spread*spread));
            out.slope+=(steep*cos(6.2832/ring_m*x)/max(r,1e-4))*off;
        } }
        out.slope*=free*seen;
    }
    // The mean square of the slopes above, over all places and all ages, for a drop per
    // m2 and s: 1.2e-5, half of it along each axis.
    out.hidden=0.6e-5*rate*free*(1.-seen*seen*min(1.,1./odds));
    return out;
}
/// The border nearest to a place between two cells of a net, as holes leave it
/// in a sheet of water or in foam.
struct Border {
    away:f32,       // metres to it
    round:f32,      // the same in a cell without corners
    toward:vec2f,   // unit way into the cell, in metres along both axes
    along:f32,      // metres along the border
    dice:f32,       // belongs to the cell
}
fn cell_dice(at:vec2f, seed:f32)->vec3f {
    let q=bitcast<vec2u>(vec2i(at));
    return body_dice(q.x*73u+u32(seed),q.y+7919u).xyz;
}
/// Voronoi cells of `q`, one wide on average, of which each shows `size`
/// metres wide.
fn border_at(q:vec2f, size:vec2f, seed:f32)->Border {
    let cell=floor(q);
    let f=q-cell;
    var best=vec2f(0.);
    var near=9.;
    var who=vec2f(0.);
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=vec2f(f32(i),f32(j));
        let r=g+0.1+0.8*cell_dice(cell+g,seed).xy-f;
        let d=dot(r,r);
        if d<near { near=d; best=r; who=g; }
    } }
    var out=Border(9.,9.,vec2f(1.,0.),0.,cell_dice(cell+who,seed).z);
    let soft=0.07*sqrt(size.x*size.y);
    var all=0.;
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=who+vec2f(f32(i),f32(j));
        let r=g+0.1+0.8*cell_dice(cell+g,seed).xy-f;
        let across=r-best;
        if dot(across,across)<1e-5 { continue; }
        // A straight border stays one where the sheet is stretched.
        let slope=across/size;
        let steep=length(slope);
        let away=dot(0.5*(best+r),across)/steep;
        all+=exp(-away/soft);
        if away<out.away {
            out.away=away;
            out.toward=-slope/steep;
            out.along=dot(q*size,vec2f(-slope.y,slope.x))/steep;
        }
    } }
    out.round=-soft*log(max(all,1e-20));
    return out;
}
/// Foam ends in single bubbles, so its cover comes to nothing over this much, or over
/// a third of the holes where these are small. By assumption.
const FOAM_ENDS_M=0.014;
/// Width of its holes. The last ones are single bubbles, which show close by. Each size
/// spreads by a factor of three around these, so that together they leave no gap. All by
/// assumption: beside a swimmer holes are a centimetre to a hand wide.
const FOAM_HOLES_M=vec3f(0.42,0.13,0.035);
/// Metres between two pixels where they are farthest apart, or a mean of both ways.
fn foam_pixel(apart:mat2x2f)->f32 {
    return max(sqrt(abs(determinant(apart))),0.4*sqrt(max(dot(apart[0],apart[0]),dot(apart[1],apart[1]))));
}
/// Holes as bubbles leave them: cells of a net in which some push the others aside
/// (a power diagram), so that wide ones lie beside narrow ones.
struct Hole {
    away:f32,       // metres to the nearest wall, in a cell without corners
    toward:vec2f,   // unit way into the cell
    dice:vec2f,     // of the cell, and of those behind its nearest walls
}
fn foam_hole(q:vec2f, cell:f32, seed:f32)->Hole {
    const PUSH=0.25;
    const ROUND=12.;
    let base=floor(q);
    let f=q-base;
    var best=vec3f(0.);
    var near=9.;
    var who=vec2f(0.);
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=vec2f(f32(i),f32(j));
        let r=vec3f(g+0.05-f,0.)+cell_dice(base+g,seed)*vec3f(0.9,0.9,1.);
        let d=dot(r.xy,r.xy)-PUSH*r.z*r.z;
        if d<near { near=d; best=r; who=g; }
    } }
    var out=Hole(9.,vec2f(1.,0.),best.zz);
    var all=1e-20;
    var beside=vec2f(0.,1e-20);
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=who+vec2f(f32(i),f32(j));
        let r=vec3f(g+0.05-f,0.)+cell_dice(base+g,seed)*vec3f(0.9,0.9,1.);
        let across=r.xy-best.xy;
        let wide=dot(across,across);
        if wide<1e-5 { continue; }
        let per=inverseSqrt(wide);
        let away=0.5*per*(dot(best.xy+r.xy,across)+PUSH*(best.z*best.z-r.z*r.z));
        let close=exp(-ROUND*away);
        all+=close;
        // Two that meet at a wall have to agree on it, so only the nearest counts.
        let nearest=close*close*close*close*close*close;
        beside+=nearest*vec2f(r.z,1.);
        if away<out.away { out.away=away; out.toward=-across*per; }
    } }
    // Where three cells meet this would lie beyond the wall.
    out.away=max(-log(all),0.)*(cell/ROUND);
    out.dice.y=beside.x/beside.y;
    return out;
}
/// Share of a net of holes that foam covers at a place, when it covers `share`
/// of the whole. `cell` is the width of the holes in metres, and threads are thinner
/// where they are `uneven` above 1. One thinner than a pixel, or than its bubbles, does
/// not get wider by that but paler.
fn foam_net(q:vec2f, cell:f32, share:f32, uneven:f32, apart:mat2x2f, pixel:f32, seed:f32)->f32 {
    let seen=smoothstep(3.,8.,cell/pixel);
    if seen<=0. || share>0.995 { return share; }
    let hole=foam_hole(q/cell,cell,seed);
    // Holes grow from the middle of each cell, at a pace of its own. Some stay closed for
    // long and are the last patches.
    let bare=clamp((1.-share)*(0.5+hole.dice),vec2f(0.),vec2f(1.));
    let wall=0.5*cell*pow(1.-sqrt(bare),vec2f(uneven));
    let blur=2.*length(vec3f(hole.toward*apart,0.5*min(FOAM_ENDS_M,0.35*cell)));
    let cover=clamp((min(hole.away+0.5*blur,wall.x)-max(hole.away-0.5*blur,-wall.y))/blur,0.,1.);
    return mix(share,mix(cover,1.,smoothstep(0.96,0.995,share)),seen);
}
/// How thick foam lies that covers so much, from 0 for one layer of bubbles to 1.
fn foam_thick(share:f32, churned:f32)->f32 { return smoothstep(-1.5,1.5,2.*share-1.4+0.2*churned); }
/// Share of the light that foam sends back, thin and thick. By eye: whitecaps of the sea
/// send back 0.22 over their life, less than half of what dense foam does (Koepke 1984).
const FOAM_WHITE=vec2f(0.34,0.6);
/// Metres from one raft of foam to the next.
const RAFTS=vec3f(0.23,0.7,2.3);
/// Metres by which the rim of a wash is torn out and in, at a place that goes with it. By
/// assumption. Much more would fold it over itself.
fn foam_frays(at:vec2f)->vec2f {
    let wide=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/0.55,7.5)*(1./32.),0.).xz;
    let fine=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/0.17,14.5)*(1./32.),0.).xz;
    return 0.055*wide+0.02*fine;
}
/// Foam at a place on the water it lies on: how much of it is covered, the slope of its
/// rough top along x and z, and how thick it is, from 0 for one layer of bubbles to 1. At a
/// share of 0.9 it is a closed raft with a few holes, at 0.4 lace, at 0.1 single threads
/// that one sees through. It is `calm` at 1, and torn into streaks at 0. What was churned
/// just now is no lace yet: its white is broken, and single bubbles float all over the
/// water between.
fn foam_at(at:vec2f, whole:f32, apart:mat2x2f, calm:f32, churned:f32)->vec4f {
    let pixel=foam_pixel(apart);
    // Small eddies gather it here and leave water bare there. Its odds vary, so
    // that a closed cover stays closed.
    let seen=smoothstep(vec3f(3.),vec3f(8.),RAFTS/pixel);
    let field=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/RAFTS.z,21.5)*(1./32.),0.);
    let raft=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.05*field.xz)/RAFTS.y,3.5)*(1./32.),0.);
    let shred=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.02*raft.xz)/RAFTS.x,11.5)*(1./32.),0.);
    let fine=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.006*shred.xz)/0.07,0.5)*(1./32.),0.);
    let near=smoothstep(3.,8.,0.07/pixel);
    let clumps=0.75*(field.w*seen.z+raft.w*seen.y)+(0.45+0.3*churned)*shred.w*seen.x+0.4*churned*fine.w*near;
    let haze=0.35*churned*whole*whole;
    let rest=(whole-haze)/(1.-haze);
    let odds=rest/(1.-rest)*exp(1.1*clumps);
    let share=odds/(1.+odds);
    // Its threads are bent at every size.
    let bend=(0.028*raft.xz+0.009*shred.xz+0.002*fine.xz);
    // Little foam is one layer of bubbles, and one sees through them: it lies on more
    // of the water and is paler for it. How much is an assumption.
    let dense=mix(0.4+0.2*churned,1.,smoothstep(0.,0.5,share));
    // Bubbles burst and leave ever larger holes: first small ones, then those as wide as
    // a hand, and the largest where it is thin and old. Which of them there are differs
    // from place to place.
    let place=0.5+0.5*clamp(raft.w*0.6-field.w*0.5,-1.,1.);
    let large=mix(0.5,(0.2+0.6*place)*(1.-0.8*smoothstep(0.1,0.6,share)*(1.-churned))*(1.-0.4*churned),calm);
    let small=mix(0.5,0.6*(1.-large)*(1.-0.6*smoothstep(0.4,0.9,share)),calm);
    let part=pow(vec3f(share/dense),vec3f(large,small,1.-large-small));
    let q=at+bend;
    let uneven=clamp(1.+0.45*shred.w,0.4,2.);
    var cover=dense*foam_net(q,FOAM_HOLES_M.x,part.x,uneven,apart,pixel,3.);
    if cover>0.004 { cover*=foam_net(q,FOAM_HOLES_M.y,part.y,uneven,apart,pixel,11.); }
    if cover>0.004 { cover*=foam_net(q,FOAM_HOLES_M.z,part.z,1.,apart,pixel,21.); }
    // It is thick where it was gathered, and its top is rough at every size.
    let thick=foam_thick(share+0.5*(raft.w*seen.y+shred.w*seen.x+fine.w*near),churned);
    let slope=0.05*seen.y*raft.xz+0.08*seen.x*shred.xz+0.1*near*fine.xz;
    return vec4f(1.-(1.-clamp(cover,0.,1.))*(1.-haze),slope,thick);
}
// Foam moves with the water under it. Where the flow alone is known, two
// copies start again in turn, so that none is ever stretched far.
const FOAM_PERIOD=2.4;
/// Water that turns draws foam out along its way, but not for ever: once it was drawn out
/// by this much of its length it tears, and what is left lies as the water around it on
/// average has moved it. By assumption.
const FOAM_TEARS=vec2f(0.5,1.2);
/// Air in deep, slow water was stirred just now, by something small, and the water a hand
/// beside it flows another way. So its foam tears after this many metres of its way. In
/// water that shoots over its bed foam is drawn into streaks instead, from the first to
/// the second of these Froude numbers. By assumption.
const FOAM_WAY_M=0.05;
const FOAM_SHOOTS=vec2f(0.2,0.45);
/// Bubbles that hang below foam while it is churned up, in areas of those on top of it.
/// By assumption.
const FOAM_HANGS=2.;
/// Cross section over area of the bubbles below a place that are not in the cells of the
/// water: those of a race, and those under what was churned.
fn water_milk(w:Water)->f32 { return w.milk+FOAM_HANGS*w.churned*w.foam; }
/// How far down a wash carries them, by assumption: a wheel's radius and some.
const BUBBLES_DEEP_M=0.5;
/// Volume share of bubbles that are still below the surface.
fn water_bubbles(w:Water)->f32 { return w.air*(1.-exp(-max(w.depth,0.)/BUBBLES_HANG_M)); }
/// Clouds of air and silt that lie under a place of the surface: their light, and
/// the share that they let through of what comes from below them.
fn water_clouds(w:Water, n:vec3f)->vec4f {
    // They are drawn as if the surface were level. Its waves shift them by as much
    // as they bend a ray on the first half metre.
    let level=refract(-w.view,vec3f(0.,1.,0.),1./1.333);
    let ray=refract(-w.view,n,1./1.333);
    let shift=(level.xz/level.y-ray.xz/min(ray.y,-0.2))*min(max(w.depth,0.),0.5);
    return textureSampleLevel(behind_clouds,behind_sampler,water_project(w.p+vec3f(shift.x,0.,shift.y)).xy,0.);
}
/// Two foams of which neither knows of the other: how much both cover, and the look of
/// whichever has more.
fn foam_over(a:vec4f, b:vec4f)->vec4f {
    return vec4f(a.x+b.x-a.x*b.x,(a.x*a.yzw+b.x*b.yzw)/max(a.x+b.x,1e-6));
}
/// Foam that somebody keeps, who knows how far it has come. It covers `share` of the water.
fn foam_kept(l:Lace, share:f32, w:Water)->vec4f {
    // Some always burst, so that it never closes for good, least of all while it is churned.
    let most=min(share,mix(0.88,0.84,l.churned));
    if most<0.004 { return vec4f(0.); }
    let torn=smoothstep(FOAM_TEARS.x,FOAM_TEARS.y,l.drawn);
    var sum=vec4f(0.);
    if torn<1. { sum+=(1.-torn)*foam_at(w.p.xz-l.come,most,l.apart,1.,l.churned); }
    if torn>0. { sum+=torn*foam_at(w.p.xz-l.around+5.1,most,w.steps,1.,l.churned); }
    return sum;
}
/// Foam on the water at a point, as `foam_at` has it.
fn water_foam(w:Water)->vec4f {
    // Bubbles below the surface, of which a fifth has come up as foam.
    let risen=1.-exp(-0.2*1.5*w.air*max(w.depth,0.)/BUBBLE_M);
    if RAFTS.z<3.*w.pixel {
        let share=min(1.-(1.-w.foam)*(1.-risen),0.94);
        return vec4f(share,0.,0.,foam_thick(share,w.churned));
    }
    // Where both have some it is one foam, and looks like that of whoever has more. Two
    // patterns on each other would close all of their holes.
    var kept=vec4f(0.);
    let fine=smoothstep(0.3,0.7,w.stirred.share/max(w.stirred.share+w.lies.share,1e-6));
    if fine<1. { kept+=(1.-fine)*foam_kept(w.lies,w.foam,w); }
    if fine>0. { kept+=fine*foam_kept(w.stirred,w.foam,w); }
    let share=min(risen,0.94);
    if share<0.004 { return kept; }
    // Of this the flow alone is known. Where it stands nothing starts again.
    var sum=vec4f(0.);
    let pace=length(w.flow);
    let still=1.-smoothstep(0.02,0.06,pace);
    if still>0. { sum+=still*foam_at(w.p.xz,share,w.steps,1.,0.); }
    let calm=1.-smoothstep(FOAM_SHOOTS.x,FOAM_SHOOTS.y,pace/sqrt(max(frame.ripples[2].z,1e-3)*max(w.depth,0.01)));
    // Each step halves the time, and two of them go over into each other. A copy shows
    // most within a third of its time.
    let steps=calm*clamp(log2(0.35*FOAM_PERIOD*pace/FOAM_WAY_M),0.,3.);
    let further=smoothstep(0.2,0.8,fract(steps));
    for(var i=0;i<4;i++) {
        let step=floor(steps)+f32(i/2);
        let period=FOAM_PERIOD*exp2(-step);
        let phase=fract(frame.settings.z/period+0.5*f32(i%2));
        let weight=(1.-still)*select(1.-further,further,i>1)*smoothstep(0.,1.,1.-abs(2.*phase-1.));
        if weight<=0.002 { continue; }
        let gone=(phase-0.5)*period;
        sum+=weight*foam_at(w.p.xz-w.flow*gone+7.3*f32(i%2)+3.1*step,share,w.steps-gone*w.runs,calm,0.);
    }
    return foam_over(kept,sum);
}
// Sunlight from every facet a pixel covers, for an anisotropic Gaussian slope distribution
// aligned with the wind direction `(sigma_u^2, sigma_c^2)`.
fn water_glint_aniso(w:Water,n:vec3f,var_uc:vec2f)->vec3f {
    let h=normalize(w.view+frame.sun.xyz);
    let nh=max(dot(n,h),1e-3);
    let nl=max(dot(n,frame.sun.xyz),0.);
    let nv=max(dot(n,w.view),0.05);
    let wind_u=frame.wind_meta[0].zw;
    let has_wind=dot(wind_u,wind_u)>0.5;
    let u_raw=select(vec3f(0.,0.,1.),vec3f(wind_u.x,0.,wind_u.y),has_wind);
    let t_u=normalize(u_raw-n*dot(u_raw,n));
    let t_c=cross(n,t_u);
    let hu=dot(h,t_u)/nh;
    let hc=dot(h,t_c)/nh;
    let su2=max(var_uc.x+2e-5,2e-5);
    let sc2=max(var_uc.y+2e-5,2e-5);
    let d=exp(-0.5*(hu*hu/su2+hc*hc/sc2))/(6.2831853*sqrt(su2*sc2)*nh*nh*nh*nh);
    let shade=min(1.,min(2.*nh*nv,2.*nh*nl)/max(dot(w.view,h),1e-3));
    let f=water_fresnel(max(dot(w.view,h),0.));
    return min(d*shade*f/(4.*nv),900.)*frame.insolation.rgb*(w.sun*frame.sun.w);
}
// Isotropic compatibility wrapper (expects `variance = 2 * sigma^2`).
fn water_glint(w:Water,n:vec3f,variance:f32)->vec3f {
    return water_glint_aniso(w,n,vec2f(0.5*variance));
}
