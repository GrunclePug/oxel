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
/// Unified 2D Gaussian slope-cone mirror integrator over `behind` + `behind_depth`.
/// Returns accumulated radiance in `rgb` and the unresolved analytic-sky weight in `a`
/// (so callers evaluate `water_sky` / `sky_smeared` only when a tap leaves the screen or
/// hits the solar mask, never on pure solid-bank pixels).
fn water_cone_integrate(
    center:vec2f,
    p:vec3f,
    ray:vec3f,
    ref_z:f32,
    tall:f32,
    wide:f32,
    trough:vec3f,
    is_far:bool,
    near_sun:bool,
    fast:bool,
)->vec4f {
    let near=frame.phase.w;
    let dx_min=frame.viewport.z;
    let dy_min=frame.viewport.w;
    let at_c=vec2f(clamp(center.x,dx_min,1.-dx_min),clamp(center.y,dy_min,1.-dy_min));
    // Calm mirror fast-path: single crisp sample when slope cone is sub-1.5 pixels.
    if tall<1.5*dy_min {
        if center.y<=dy_min { return vec4f(0.,0.,0.,1.); }
        if center.y>=1.-dy_min { return vec4f(trough,0.); }
        let zc=behind_depth(at_c);
        if zc<=0. {
            let vis=select(0.,water_visible(at_c)*smoothstep(0.01,0.07,at_c.y),!near_sun);
            return vec4f(vis*behind_at(at_c),1.-vis);
        }
        let pc=unproject(at_c,zc);
        if is_far {
            if pc.y>=p.y-0.06 && dot(pc-p,ray)>1. { return vec4f(water_clears(behind_at(at_c),pc),0.); }
            return vec4f(trough,0.);
        }
        let there=zc*ref_z/near;
        if there>0.55 && there<1.8 && water_visible(at_c)>0.5 {
            return vec4f(water_clears(behind_at(at_c),pc),0.);
        }
        return select(vec4f(0.,0.,0.,1.),vec4f(trough,0.),there>=1.8);
    }
    let half_v=select(3,1,fast);
    let step_v=select(0.55,0.85,fast);
    let use_h=!fast && wide>1.2*dx_min;
    var solid_sum=vec3f(0.);
    var solid_w=0.;
    var solid_z_w=0.;
    var sky_sum=vec3f(0.);
    var sky_w=0.;
    var out_sky_w=0.;
    var below_w=0.;
    for(var kv=-half_v;kv<=half_v;kv++) {
        let uy=step_v*f32(kv);
        let wy=exp(-0.5*uy*uy);
        let py=center.y+tall*uy;
        if py<=dy_min {
            out_sky_w+=wy;
            continue;
        }
        if py>=1.-dy_min {
            below_w+=wy;
            continue;
        }
        // Central rows use 3 horizontal taps; outer rows use 2 staggered taps for smooth 2D support.
        let h_count=select(1,select(2,3,abs(kv)<=1),use_h);
        for(var hi=0;hi<h_count;hi++) {
            var ux=0.;
            var wx=1.;
            if h_count==3 {
                ux=f32(hi-1);
                wx=select(0.25,0.5,hi==1);
            } else if h_count==2 {
                ux=select(-0.7,0.7,hi==1);
                wx=0.5;
            }
            let w=wy*wx;
            let at=vec2f(clamp(center.x+wide*ux,dx_min,1.-dx_min),py);
            let z=behind_depth(at);
            if z<=0. {
                let vis=select(0.,water_visible(at)*smoothstep(0.01,0.07,py),!near_sun);
                if vis>1e-4 {
                    sky_sum+=(w*vis)*behind_at(at);
                    sky_w+=w*vis;
                }
                out_sky_w+=w*(1.-vis);
            } else if is_far {
                if fast {
                    // Fast path avoids per-tap matrix unproject: distant land lies beyond 18 m.
                    if z*18.<near && water_visible(at)>0.5 {
                        solid_sum+=w*behind_at(at);
                        solid_w+=w;
                        solid_z_w+=w*z;
                    } else {
                        below_w+=w;
                    }
                } else {
                    let tp=unproject(at,z);
                    if tp.y>=p.y-0.06 && dot(tp-p,ray)>1. && water_visible(at)>0.5 {
                        solid_sum+=w*behind_at(at);
                        solid_w+=w;
                        solid_z_w+=w*z;
                    } else {
                        below_w+=w;
                    }
                }
            } else {
                let there=z*ref_z/near;
                if there>0.55 && there<1.8 && water_visible(at)>0.5 {
                    solid_sum+=w*behind_at(at);
                    solid_w+=w;
                    solid_z_w+=w*z;
                } else if there>=1.8 {
                    below_w+=w;
                } else {
                    out_sky_w+=w;
                }
            }
        }
    }
    let inv_tot=1./max(solid_w+sky_w+out_sky_w+below_w,1e-4);
    var res=sky_sum+below_w*trough;
    if solid_w>1e-4 {
        let avg_z=solid_z_w/solid_w;
        let clear_solid=water_clears(solid_sum/solid_w,unproject(at_c,avg_z));
        res+=solid_w*clear_solid;
    }
    return vec4f(res*inv_tot,out_sky_w*inv_tot);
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
fn water_meets(uv:vec2f,far:f32,fast:bool)->f32 {
    if far<16. { return select(0.,behind_depth(uv),water_visible(uv)>0.); }
    let at=water_beside(uv);
    let center=behind_depth(at);
    if fast || center>0. { return center; }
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
    let rim_y=smoothstep(0.,0.08,at.y)*smoothstep(0.,0.08,1.-at.y);
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let tall=min(max(spread*0.5*length(row),3.*frame.viewport.w),0.08);
    var sky_ok=0.;
    var seen=vec3f(0.);
    if h.z>frame.phase.w && at.y>0. && at.y<1. {
        if fast {
            if behind_depth(at)<=0. {
                sky_ok=1.;
                seen=behind_at(at);
            }
        } else {
            var s_sum=vec3f(0.);
            var s_w=0.;
            for(var k=-1;k<=1;k++) {
                let w=select(0.25,0.5,k==0);
                let q=vec2f(at.x,clamp(at.y+0.75*tall*f32(k),frame.viewport.w,1.-frame.viewport.w));
                if behind_depth(q)<=0. {
                    s_sum+=w*behind_at(q);
                    s_w+=w;
                }
            }
            sky_ok=s_w;
            if s_w>1e-4 { seen=s_sum/s_w; }
        }
    }
    let there=rim_y*water_visible(at)*(1.-sun)*sky_ok;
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
    let near=frame.phase.w;
    let trough=0.22*style_sky(normalize(vec3f(environment.x,0.06,environment.z)));
    let near_sun=dot(ray,frame.solar.xyz)>0.985;
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let col=vec3f(frame.view_proj[0].x,frame.view_proj[1].x,frame.view_proj[2].x);
    let proj_y=0.5*length(row);
    let proj_x=0.5*length(col);
    // Start above a fraction of the surface pixel so distant water skips sub-pixel steps.
    var start=0.;
    var end=max(0.04,0.35*w_pixel);
    var weight=0.;
    var sky_weight=0.;
    var color=vec3f(0.);
    var was_front=true;
    var wall_hit=false;
    var wall_color=vec3f(0.);
    var far_hit=false;
    var far_dist=150.;
    let steps=select(28,8,fast);
    let refine=select(4,2,fast);
    // Full reaches ~1200 m; fast reaches ~220 m. Only march upward rays; downward rays
    // continue smoothly through the horizon cone + Gaussian trough visibility below.
    if ray.y>0. {
        for (var j=0; j<steps; j++) {
            let q=water_project(p+ray*end);
            if q.z<=near || water_visible(water_beside(q.xy))<=0. {break;}
            let scene=water_meets(q.xy,end,fast);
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
                    let sample_z=water_meets(v.xy,end,fast);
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
                let z=water_meets(h.xy,end,fast);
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
                    if hi>=22. {
                        // Far bank/forest/island hit: hand off to the unified far-shore 2D Gaussian
                        // cone integrator below using the same `cone_ray` projection so hits and
                        // near-misses never teleport vertically across a branch switch.
                        far_hit=true;
                        far_dist=hi;
                        break;
                    }
                    let fade=water_visible(at)*smoothstep(0.,0.06,at.y)*smoothstep(0.,0.06,1.-at.y)*smoothstep(0.,0.025,ray.y);
                    let hit_w=(1.-weight)*coverage;
                    if fast {
                        color+=hit_w*fade*water_radiance(at,sample_p);
                        sky_weight+=hit_w*(1.-fade);
                    } else {
                        let tall_near=min(spread_v*hi*proj_y/max(h.z,1e-4),0.055);
                        let wide_near=min(spread_h*hi*proj_x/max(h.z,1e-4),0.018);
                        let near_c=water_cone_integrate(at,p,ray,h.z,tall_near,wide_near,trough,false,near_sun,false);
                        color+=hit_w*fade*near_c.rgb;
                        sky_weight+=hit_w*(1.-fade+fade*near_c.a);
                    }
                    weight+=hit_w;
                    if weight>=0.999 {break;}
                }
            }
            was_front=front;
            start=end;
            end+=select(
                select(min(0.06+0.32*end,0.32+0.46*max(0.,end-3.5)),0.20+0.90*end,fast),
                select(0.48*end,1.25*end,fast),
                end>16.
            );
        }
    }
    var miss_w=1.-weight;
    if miss_w>0.001 && wall_hit && !was_front {
        color+=wall_color*miss_w;
        miss_w=0.;
    } else if miss_w>0.001 {
        // Unified far-shore & horizon 2D Gaussian cone integration: handles far bank hits,
        // skyline near-misses, and grazing rays smoothly with one continuous kernel and
        // smooth band blend into `water_sky` (zero 1-pixel branch switches).
        let tall_far=min(spread_v*proj_y,0.052);
        let wide_far=min(spread_h*proj_x,0.020);
        let cone_ray=normalize(vec3f(toward.x,max(toward.y,-0.04),toward.z));
        let hc=water_project(p+cone_ray*far_dist);
        let center=water_beside(hc.xy);
        let band_lo=smoothstep(-2.5*max(spread_v,0.04),-1.2*max(spread_v,0.04),toward.y);
        let band_hi=smoothstep(0.32+2.4*spread_v,0.22+1.2*spread_v,toward.y);
        let band_blend=select(select(band_lo*band_hi,0.,fast),1.,far_hit);
        if band_blend>1e-4 && hc.z>near && water_visible(center)>0. {
            let rim_fade=band_blend*smoothstep(0.,0.06,center.y)*smoothstep(0.,0.06,1.-center.y);
            let cone_c=water_cone_integrate(center,p,cone_ray,0.,tall_far,wide_far,trough,true,near_sun,fast);
            color+=miss_w*rim_fade*cone_c.rgb;
            sky_weight+=miss_w*(1.-rim_fade+rim_fade*cone_c.a);
        } else {
            sky_weight+=miss_w;
        }
        miss_w=0.;
    }
    if sky_weight>1e-4 {
        let sky_col=water_sky(p,environment,view_var.x,spread_v,fast);
        let dir_col=mix(trough,sky_col,smoothstep(-0.02,0.06,environment.y));
        color+=sky_weight*dir_col;
    }
    // Smooth Gaussian horizon visibility applied continuously across both sides of `toward.y == 0`
    // so grazing wave backs transition into shadowed trough self-reflection without a step at 0.
    let horiz_s=max(spread_v,0.04);
    if toward.y<2.5*horiz_s {
        let clear_share=water_phi(toward.y/horiz_s);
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
fn wind_streaks(xz:vec2f, fast:bool)->f32 {
    let dir=frame.wind_meta[0].zw;
    let cross_w=vec2f(dir.y,-dir.x);
    let world_xz=coarse(vec3f(xz.x,0.,xz.y)).xz;
    let u=dot(world_xz,dir)-frame.wind_meta[3].x;
    let c=dot(world_xz,cross_w);
    let s1=textureSampleLevel(noise_volume,pack_sampler,(vec3f(c*(1./14.),0.,u*(1./70.))+vec3f(3.1,0.,11.7))*(1./32.),0.).w;
    if fast { return s1; }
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
/// 24 eye-only directional gravity-capillary short waves (4.7 cm..34 cm, 4 octaves x 6 waves)
/// below the 0.30 m hull cutoff: pure analytic sinusoids (`ku, kc, weight, phase`) that form
/// sharp intersecting multi-scale wind ripples with zero texture aliasing and exact anisotropic
/// Cox-Munk slope-variance conservation (`drawn_var + hidden_uc == total_uc` at every distance).
const SHORT_WAVES=array<vec4f, 24>(
    vec4f(  18.6160,    2.2858, 0.096667, 0.7000), // oct 0  lam=0.335m ang=+7.0
    vec4f(  20.6176,   -6.8986, 0.096667, 3.1000), // oct 0  lam=0.289m ang=-18.5
    vec4f(  22.2486,   12.3326, 0.096667, 5.4999), // oct 0  lam=0.247m ang=+29.0
    vec4f(  14.4864,  -13.9893, 0.096667, 1.6167), // oct 0  lam=0.312m ang=-44.0
    vec4f(  12.9400,   19.5502, 0.096667, 4.0167), // oct 0  lam=0.268m ang=+56.5
    vec4f(   9.8758,  -25.7275, 0.096667, 0.1334), // oct 0  lam=0.228m ang=-69.0
    vec4f(  30.3303,   -6.1708, 0.090000, 2.5334), // oct -1 lam=0.203m ang=-11.5
    vec4f(  33.1004,   13.3734, 0.090000, 4.9334), // oct -1 lam=0.176m ang=+22.0
    vec4f(  35.0939,  -22.3573, 0.090000, 1.0501), // oct -1 lam=0.151m ang=-32.5
    vec4f(  24.8986,   22.0284, 0.090000, 3.4501), // oct -1 lam=0.189m ang=+41.5
    vec4f(  22.6574,  -31.1853, 0.090000, 5.8501), // oct -1 lam=0.163m ang=-54.0
    vec4f(  17.2984,   41.7619, 0.090000, 1.9669), // oct -1 lam=0.139m ang=+67.5
    vec4f(  49.5654,   12.3580, 0.080000, 4.3668), // oct -2 lam=0.123m ang=+14.0
    vec4f(  53.7217,  -25.0508, 0.080000, 0.4836), // oct -2 lam=0.106m ang=-25.0
    vec4f(  57.2417,   38.6100, 0.080000, 2.8836), // oct -2 lam=0.091m ang=+34.0
    vec4f(  37.5888,  -40.3090, 0.080000, 5.2835), // oct -2 lam=0.114m ang=-47.0
    vec4f(  32.5404,   55.2426, 0.080000, 1.4003), // oct -2 lam=0.098m ang=+59.5
    vec4f(  23.1144,  -71.1389, 0.080000, 3.8003), // oct -2 lam=0.084m ang=-72.0
    vec4f(  83.9753,  -12.5502, 0.066667, 6.2002), // oct -3 lam=0.074m ang=-8.5
    vec4f(  93.4172,   34.9273, 0.066667, 2.3170), // oct -3 lam=0.063m ang=+20.5
    vec4f( 101.6178,  -61.0581, 0.066667, 4.7170), // oct -3 lam=0.053m ang=-31.0
    vec4f(  64.7639,   65.9042, 0.066667, 0.8337), // oct -3 lam=0.068m ang=+45.5
    vec4f(  57.4066,  -91.8697, 0.066667, 3.2337), // oct -3 lam=0.058m ang=-58.0
    vec4f(  43.5235,  126.4015, 0.066667, 5.6337), // oct -3 lam=0.047m ang=+71.0
);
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
        let fast=frame.picture.water_mirrors_and_shadows<=2u;
        let lee=wind_lee_at(w.p.xz);
        let g_along=wind_gust_along(w.p.xz);
        let streaks=wind_streaks(w.p.xz,fast);
        let gust_wind=clamp(1.+0.35*g_along+0.25*streaks,0.22,1.85);
        let gust_wave=clamp(1.+0.25*(clamp(1.+0.35*g_along,0.35,1.75)-1.),0.55,1.45);
        let u_eff=u10*lee*gust_wind;
        // Viscous capillary-wave wind-onset threshold (~0.45–1.35 m/s; Munk 1947, Kahma &
        // Donelan 1988): calm air (0.4 m/s) stays a near-glass mirror instead of smearing.
        let onset=smoothstep(0.45,1.35,u_eff);
        // Clean-surface Cox & Munk (1954) anisotropic slope variance [along, across].
        let cm_u=3.16e-3*u_eff*ramp*onset*calm*r*r;
        let cm_c=(0.003*smoothstep(0.,3.5,u_eff)+1.92e-3*u_eff)*ramp*onset*calm*r*r;
        let shallow_fade=smoothstep(0.,0.08,w.depth);
        let env=lee*gust_wave*r*shallow_fade;
        let d2=w.depth*w.depth;
        for(var i=0u;i<count;i++) {
            let c=frame.wind_waves[i];
            let k2=dot(c.xy,c.xy);
            let kd2=k2*d2;
            // Skip `sqrt` and `tanh` in deep water (kd >= 3.5 -> tanh(kd) >= 0.9982).
            let shoal=select(tanh(sqrt(kd2)),1.,kd2>=12.25);
            let a=c.z*env*shoal;
            let ku=dot(c.xy,dir);
            let kc=dot(c.xy,cross_w);
            // Physical 2nd-order Stokes crest sharpening: sharper crests and flatter troughs.
            let ak=select(min(a*sqrt(k2),0.38),0.,fast);
            let stokes=0.30*ak;
            let v_uc=0.5*a*a*vec2f(ku*ku,kc*kc);
            full_res+=(1.+stokes*stokes)*v_uc;
            // Specular-safe directional Nyquist filter (4..9 px per wavelength) so steep waves
            // transfer unresolved slope variance cleanly into `hidden_uc` instead of aliasing
            // reflected rays across skylines between adjacent pixels.
            let dpx=dot(c.xy,w.steps[0]);
            let dpy=dot(c.xy,w.steps[1]);
            let ps2=dpx*dpx+dpy*dpy;
            if ps2>=2.467 { continue; }
            let seen=select(smoothstep(4.0,9.0,6.2831853*inverseSqrt(max(ps2,1e-12))),1.,ps2<=0.487);
            let s2=seen*seen;
            let ph=dot(c.xy,w.p.xz)+c.w;
            var ds=-seen*a*sin(ph);
            var h2_s2=0.;
            if !fast && 4.*ps2<2.467 {
                let seen2=select(smoothstep(4.0,9.0,3.1415927*inverseSqrt(max(ps2,1e-12))),1.,4.*ps2<=0.487);
                h2_s2=seen2*seen2*stokes*stokes;
                ds-=seen2*a*stokes*sin(2.*ph);
            }
            drawn_var+=(s2+h2_s2)*v_uc;
            slope+=ds*c.xy;
            // Anisotropic per-axis slope variation of this resolved wave across one pixel.
            cone_var_uc+=(1./12.)*(min(ps2,6.25)*s2+min(4.*ps2,6.25)*h2_s2)*v_uc;
        }
        // Exact view-independent total slope variance target.
        let total_uc=max(vec2f(cm_u,cm_c),full_res);
        // Eye-only intersecting directional short waves (4.7 cm..34 cm in Full): pure analytic
        // sinusoids under local gravity (`ripple_way`), specular-Nyquist-filtered (5..11 px) so
        // 1-pixel normal aliasing is impossible and `drawn_var + hidden_uc == total_uc` everywhere.
        // Fast keeps all sub-cutoff slope variance in `hidden_uc` to stay under its 1.2 ms budget.
        let sub_uc=max(total_uc-full_res,vec2f(0.));
        if !fast && sub_uc.x+sub_uc.y>1e-7 {
            let world_xz=coarse(w.p).xz;
            let d_fade=smoothstep(0.,0.06,w.depth+0.005);
            let target_uc=0.80*d_fade*d_fade*sub_uc;
            // Exact 2x2 variance solve for Group A (near-wind) and Group B (oblique) waves.
            let au=0.852618;
            let ac=0.147382;
            let bu=0.310637;
            let bc=0.689363;
            let inv_det=1./0.541982;
            var ga=max((bc*target_uc.x-bu*target_uc.y)*inv_det,0.);
            var gb=max((au*target_uc.y-ac*target_uc.x)*inv_det,0.);
            let cap_u=au*ga+bu*gb;
            let cap_c=ac*ga+bc*gb;
            let scale=min(1.,min(
                select(1.,target_uc.x/max(cap_u,1e-9),cap_u>target_uc.x),
                select(1.,target_uc.y/max(cap_c,1e-9),cap_c>target_uc.y),
            ));
            ga*=scale;
            gb*=scale;
            let drifts=vec4f(
                dot(ripple_way(0),dir),
                dot(ripple_way(-1),dir),
                dot(ripple_way(-2),dir),
                dot(ripple_way(-3),dir),
            );
            for(var j=0u;j<24u;j++) {
                let sw=SHORT_WAVES[j];
                let k_vec=sw.x*dir+sw.y*cross_w;
                let dpx=dot(k_vec,w.steps[0]);
                let dpy=dot(k_vec,w.steps[1]);
                let ps2=dpx*dpx+dpy*dpy;
                if ps2>=1.58 { continue; }
                let seen=select(smoothstep(5.0,11.0,6.2831853*inverseSqrt(max(ps2,1e-12))),1.,ps2<=0.326);
                let s2=seen*seen;
                let k2=sw.x*sw.x+sw.y*sw.y;
                let inv_k=inverseSqrt(k2);
                let g_var=select(gb,ga,(j%6u)<3u);
                let v_tot=g_var*sw.z;
                let v_uc=(v_tot/k2)*vec2f(sw.x*sw.x,sw.y*sw.y);
                drawn_var+=s2*v_uc;
                let oct_idx=j/6u;
                let drift=drifts[oct_idx];
                let phase=dot(k_vec,world_xz)-(k2*inv_k)*drift+sw.w;
                let s_amp=sqrt(2.*v_tot);
                slope+=(-seen*s_amp*sin(phase)*inv_k)*k_vec;
                cone_var_uc+=(1./12.)*min(ps2,6.25)*s2*v_uc;
            }
        }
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
