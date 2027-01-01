// What hooks for water have in common: finding things in the picture behind a
// surface, ripples and foam. Distances are in metres. Native reversed Z. Only
// the exact far clear value (zero) is sky.
fn water_project(p:vec3f) -> vec3f {
    let q = frame.view_proj*vec4f(p,1.);
    return vec3f(q.xy/max(1e-5,q.w)*vec2f(0.5,-0.5)+0.5,q.w);
}

/// The projection is linear in homogeneous coordinates. Carry the
/// beginning and direction through the matrix once for the whole trace.
struct WaterRay {
    start:vec3f,
    turn:vec3f,
}
fn water_line(p:vec3f,ray:vec3f)->WaterRay {
    let a=frame.view_proj*vec4f(p,1.);
    let b=frame.view_proj*vec4f(ray,0.);
    let scale=vec3f(0.5,-0.5,1.);
    return WaterRay(a.xyw*scale,b.xyw*scale);
}
fn water_point(line:WaterRay,t:f32)->vec3f {
    let q=line.start+t*line.turn;
    return vec3f(q.xy/max(1e-5,q.z)+0.5,q.z);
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
/// Light from solid surfaces in the reflected cone. The remainder sees
/// the same sky, whether or not it happens to lie inside this picture.
/// A nearer occluder is no evidence of something floating over the bed.
fn water_cone_integrate(
    center:vec2f, p:vec3f, ray:vec3f, ref_z:f32, tall:f32, wide:f32, fast:bool
)->vec4f {
    let near=frame.phase.w;
    let sharp=tall<1.5*frame.viewport.w && wide<1.5*frame.viewport.z;
    let rows=select(select(3,1,fast),0,sharp);
    let step=select(0.55,0.85,fast);
    let across=!fast && wide>1.2*frame.viewport.z;
    var sum=vec3f(0.);
    var solid=0.;
    var zsum=0.;
    var total=0.;
    for(var k=-rows;k<=rows;k++) {
        let y=step*f32(k);
        let weight=exp(-0.5*y*y);
        total+=weight;
        let count=select(1,select(2,3,abs(k)<=1),across);
        for(var i=0;i<count;i++) {
            var x=0.;
            var share=weight;
            if count==3 {
                x=f32(i-1);
                share*=select(0.25,0.5,i==1);
            } else if count==2 {
                x=select(-0.7,0.7,i==1);
                share*=0.5;
            }
            let uv=center+vec2f(wide*x,tall*y);
            // A distant bank continues beside the picture. Nearby
            // objects have parallax and must keep their silhouette.
            let last=smoothstep(0.,3.,min(uv.y,1.-uv.y)*frame.viewport.y)
                *(1.-smoothstep(0.53,0.54,abs(uv.x-0.5)));
            let visible=select(water_visible(uv),last,ref_z>12. || ref_z==0.);
            if visible<=0. { continue; }
            let z=behind_depth(uv);
            if z<=0. { continue; }
            let hit=unproject(uv,z)-p;
            if hit.y<0. || dot(hit,ray)<=0. { continue; }
            if ref_z>0. {
                let there=z*ref_z/near;
                if there<0.55 || there>1.8 { continue; }
            } else if z*18.>=near { continue; }
            let w=share*visible;
            sum+=w*behind_at(uv);
            solid+=w;
            zsum+=w*z;
        }
    }
    if solid<1e-5 { return vec4f(0.,0.,0.,1.); }
    let light=water_clears(sum/solid,unproject(center,zsum/solid));
    let weight=saturate(solid/total);
    return vec4f(weight*light,1.-weight);
}

/// Only search for opaque surfaces in the picture. Folding a ray back
/// over the edge gives a second copy of whatever was just left behind.
fn water_meets(uv:vec2f,far:f32,fast:bool)->f32 {
    if fast { return behind_depth(uv); }
    if far<6. { return water_depth(uv); }
    let center=behind_depth(uv);
    if center>0. || far<16. { return center; }
    var nearest=0.;
    let off=2.*frame.viewport.zw;
    for(var i=0;i<4;i++) {
        let s=select(-1.,1.,(i&1)==0);
        let d=select(vec2f(0.,s*off.y),vec2f(s*off.x,0.),i<2);
        let z=behind_depth(uv+d);
        if z*30.<frame.phase.w { nearest=max(nearest,z); }
    }
    return nearest;
}

/// Match the continuous ray to a continuous depth on a face. At grazing
/// incidence even a fraction of a pixel of rounding can displace a hit
/// by centimetres. Gather at the centre of the four texels so the
/// sampler cannot round into the next four before the weights do.
fn water_depth(uv:vec2f)->f32 {
    let point=uv*frame.viewport.xy-0.5;
    let z=textureGather(behind_z,behind_sampler,(floor(point)+1.)*frame.viewport.zw);
    let near=max(max(z.x,z.y),max(z.z,z.w));
    let far=min(min(z.x,z.y),min(z.z,z.w));
    let f=fract(point);
    // A jump across the silhouette of a thin rail makes an
    // imaginary ramp in its reflection if the two depths are mixed.
    if far<0.995*near {
        let high=select(z.wx,z.zy,f.x>0.5);
        let nearest=select(high.x,high.y,f.y>0.5);
        if far<0.8*near { return nearest; }
        // A crease has two different slopes. The jump across
        // this pair still follows one of them. A rail in front
        // of a wall follows neither.
        let dy=abs(z.w-z.x)+abs(z.z-z.y);
        let dx=abs(z.w-z.z)+abs(z.x-z.y);
        let up=dy>dx;
        let second=select(f.y,f.x,up)>0.5;
        let pair=select(select(z.wz,z.xy,second),high,up);
        let axis=select(vec2f(1.,0.),vec2f(0.,1.),up);
        let start=floor(point)+0.5+select(vec2f(0.),axis.yx,second);
        let a=behind_depth((start-axis)*frame.viewport.zw);
        let b=behind_depth((start+2.*axis)*frame.viewport.zw);
        let d=pair.y-pair.x;
        let slopes=vec2f(pair.x-a,b-pair.y)*sign(d);
        if !any((slopes>vec2f(0.1*abs(d))) & (slopes<vec2f(4.*abs(d)))) { return nearest; }
    }
    let row=mix(z.wz,z.xy,f.y);
    return mix(row.x,row.y,f.x);
}
/// On a flat face the sampled inverse depth times clip w is linear along
/// the ray. Bracket its zero before interpolating. A screen silhouette
/// also changes sign, so both callers verify the distance at the result.
fn water_cross(line:WaterRay, start:f32, end:f32, before:f32, after:f32, steps:i32, simple:bool)->f32 {
    let near=frame.phase.w;
    var lo=start;
    var hi=end;
    var a=min(before,0.);
    var b=after;
    for(var j=0;j<steps;j++) {
        let mid=0.5*(lo+hi);
        let q=water_point(line,mid);
        var z=0.;
        if simple { z=behind_depth(q.xy); } else { z=water_depth(q.xy); }
        let residual=q.z*z-near;
        if abs(residual)<0.25*near*frame.focus.w*frame.viewport.w {return mid;}
        // A nearer silhouette can still mask the beginning of the interval.
        if residual>=0. && (before<0. || residual<z*(end-start)) {
            hi=mid;
            b=residual;
        } else {
            lo=mid;
            a=min(residual,0.);
        }
    }
    // A sudden foreground silhouette must not send the final sample
    // back to the background one texel away.
    let sharp=b-a>0.015*near;
    return select(mix(lo,hi,-a/max(b-a,1e-10)),hi,sharp && steps>3);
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

/// Filter the actual colours and coverage of far banks before a broad
/// reflection looks at them. A few point taps across dozens of pixels
/// pick out individual leaves and make a moving trough flash.
@fragment fn bank_fs(f:Fullscreen)->@location(0) vec4f {
    let near=frame.phase.w;
    var colour=vec3f(0.);
    var sum=0.;
    var depth=0.;
    for(var i=0;i<4;i++) {
        let d=vec2f(2.*f32(i&1)-1.,2.*f32(i>>1)-1.);
        let uv=f.uv+d*frame.viewport.zw;
        let z=behind_depth(uv);
        // Sky comes from the shared sky image. Nearby things have
        // parallax and are traced individually in the water pass.
        if z<=0. || z*12.>=near { continue; }
        let share=1.-smoothstep(1./24.,1./12.,z/near);
        colour+=share*behind_at(uv);
        depth+=share*z;
        sum+=share;
    }
    if sum<=1e-5 {return vec4f(0.);}
    let hit=unproject(f.uv,depth/sum);
    if water_down(hit)>0. {return vec4f(0.);}
    return vec4f(water_clears(colour/sum,hit),1.)*(0.25*sum);
}
/// Use the last strip of the bank beside the picture. The sky
/// takes over further out, where the land is no longer known.
fn bank_edge(uv:vec2f,width:vec2f)->f32 {
    let edge=min(uv,vec2f(1.)-uv);
    let weight=smoothstep(-width,width,edge+vec2f(0.04,0.));
    return weight.x*weight.y;
}
/// Footprint of the reflected sky in the opaque picture. Keep the long
/// axis of the ellipse, so that even an oblique view sees a narrow mast.
fn water_bank(center:vec2f,radius:vec2f)->vec4f {
    // Level zero holds the unfiltered clouds in the water.
    let texel=vec2f(textureDimensions(behind_clouds,1));
    let pixels=radius*texel;
    let axis=max(1.,max(pixels.x,pixels.y));
    let minor=max(1.,max(min(pixels.x,pixels.y),axis*0.35));
    let lod=1.+max(0.,log2(minor/0.68));
    let step=select(vec2f(1.,0.),vec2f(0.,1.),pixels.y>pixels.x)
        *sqrt(max(0.,axis*axis-minor*minor))*1.414214/texel;
    let a=textureSampleLevel(behind_clouds,behind_sampler,center-step,lod);
    let b=textureSampleLevel(behind_clouds,behind_sampler,center,lod);
    let c=textureSampleLevel(behind_clouds,behind_sampler,center+step,lod);
    let width=vec2f(minor)/texel;
    let bank=0.25*(a*bank_edge(center-step,width)+2.*b*bank_edge(center,width)+c*bank_edge(center+step,width));
    return vec4f(bank.rgb,1.-bank.a);
}
/// A vertical turn in a pitched camera pushes the bank past the
/// picture's sides. Near the outer edge, continue the last strip of
/// bank. Spread it over at most twice its width, preserving the order
/// and the heights of the trees all the way to the last column.
fn bank_bend(line:WaterRay)->f32 {
    let x=line.start.x/max(1e-5,line.start.z);
    let d=line.turn.x/max(1e-5,line.turn.z)-x;
    let room=max(0.,0.5-sign(d)*x-2.*frame.viewport.z);
    let k=max(0.,1.-0.25*room/max(1e-6,abs(d)));
    return d*k*k*(1.-smoothstep(0.12,0.22,abs(d)));
}

/// Where a thin object hides part of another in the direct picture,
/// look either side of it for the continuation of the same surface.
fn water_gap(line:WaterRay,p:vec3f,a:f32,b:f32,before:f32,z:f32)->vec4f {
    let near=frame.phase.w;
    let prev=water_point(line,a);
    let first=(near+before)/prev.z;
    if first<=0. || z<=1.012*first { return vec4f(0.); }
    let middle=water_point(line,b);
    let delta=length((middle.xy-prev.xy)*frame.viewport.xy);
    // A short gap only. Both flanks must be behind it, at nearly
    // the same depth, bracketing a crossing above the water.
    let end=b+min(0.12,9.*(b-a)/max(delta,0.5));
    let next=water_point(line,end);
    if next.z<=near || water_visible(next.xy)<=0. { return vec4f(0.); }
    let last=water_depth(next.xy);
    let residual=last*next.z-near;
    if last>=0.99*z || residual<0. || abs(last-first)>0.035*first { return vec4f(0.); }
    let t=-before/max(residual-before,1e-8);
    let point=unproject(next.xy,last);
    let earlier=unproject(prev.xy,first);
    if min(earlier.y,point.y)<p.y { return vec4f(0.); }
    let c1=textureLoad(behind,vec2i(prev.xy*frame.viewport.xy),0).rgb;
    let c2=textureLoad(behind,vec2i(next.xy*frame.viewport.xy),0).rgb;
    return vec4f(water_clears(mix(c1,c2,t),mix(earlier,point,t)),1.);
}
/// Reflection view-cone spread, mean sky ray, and upper-hemisphere open share
/// (`open < 1` when downward reflected rays refract back into the water body).
struct WaterReflectCone {
    spread:vec2f,
    sky_ray:vec3f,
    open:f32,
}
fn water_reflect_cone(n:vec3f, toward:vec3f, view:vec3f, cone_var:vec2f) -> WaterReflectCone {
    let cone=water_view_variance(view,cone_var);
    let blur=frame.picture.water_blur_of_mirrors;
    let variance=min(cone*blur*blur,vec2f(0.025));
    let spread=2.*sqrt(variance)*vec2f(1.,clamp(dot(view,n),0.05,1.));
    // The view cone can straddle the horizon. Average the absolute elevation
    // of the Gaussian distribution, including downward rays that bounce
    // off the next ripple. At the horizon E|x| = sqrt(2 / pi) * sigma.
    let sigma=max(spread.x,1e-4);
    let t=toward.y/sigma;
    let above=water_phi(t);
    let mean=toward.y*(2.*above-1.)+0.79788456*sigma*exp(-0.5*t*t);
    let sky_ray=normalize(vec3f(toward.x,mean,toward.z));
    // A second interface sends some light back up and lets the rest
    // through. Assume the bed changes little across one short wave.
    let second=water_fresnel(min(1.,sqrt(toward.y*toward.y+cone.x)));
    let open=above+(1.-above)*second;
    return WaterReflectCone(spread,sky_ray,open);
}
fn water_surface_raw(w:Water, ripples:Ripples) -> vec3f {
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
    let g=water_g-grad/max(1.,slope)*rise+ripples.slope;
    var surface=normalize(vec3f(-g.x,1.,-g.y));
    if w.sheet.thickness>0. { surface=sheet_normal(w.n,ripples.slope); }
    return surface;
}
fn water_surface_normal(w:Water, ripples:Ripples) -> vec3f {
    let surface=water_surface_raw(w,ripples);
    return normalize(surface+w.view*max(0.,0.001-dot(w.view,surface)));
}
/// Follow a reflected ray to the first *visible* solid above the surface.
/// Gaps in the depth image fall back to the same sky as off-screen rays.
/// Returns the reflected radiance before mixing with underwater transmission via `env.open`.
fn water_reflect_light(
    p:vec3f,n:vec3f,env:WaterReflectCone,w_pixel:f32,mirror_vis:f32,
) -> vec3f {
    let spread=env.spread;
    let sky_ray=env.sky_ray;
    var ray=sky_ray;
    let level=frame.picture.water_mirrors_and_shadows;
    if level<=1u || frame.settings.y<=1.5 {
        return sky_smeared(p,sky_ray,spread.x);
    }
    let fast=level==2u;
    let near=frame.phase.w;
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let col=vec3f(frame.view_proj[0].x,frame.view_proj[1].x,frame.view_proj[2].x);
    let ellipse=0.5*spread*vec2f(length(row),length(col));
    var start=0.;
    var before=-near;
    var reflected=vec4f(0.,0.,0.,1.);
    let has_bank=textureNumLevels(behind_clouds)>1u;
    let broad=select(0.,smoothstep(2.,6.,ellipse.x*frame.viewport.y),has_bank);
    var line=water_line(p,ray);
    // Smoothly fade SSR into prefiltered shore + sky where thick foam, deep
    // downward back-faces, or distant rough chop (12..24 m, matching the shore
    // bank handoff) makes sharp parallax invisible, while keeping nearby boats,
    // piers and banks at full reflection weight and step density.
    let vis_fade=smoothstep(0.01,0.06,mirror_vis);
    let rough_fade=select(1.,1.-smoothstep(0.07,0.16,spread.x)*smoothstep(12.,24.,line.start.z),has_bank);
    let ssr_fade=vis_fade*rough_fade;
    let coarse=1.-rough_fade;
    // Keep at least 4 bisection steps on the non-fast path so `water_cross`
    // preserves sharp foreground silhouettes (`steps > 3`).
    let refine=select(i32(round(mix(9.,4.,coarse))),2,fast);
    // For a sharp mirror close to the eye a thin bar can fit
    // between two probes. At a slope of one in five, 2 cm along
    // the ray resolves 4 mm in height. Budget the extra probes
    // only over the first half metre, retaining the distant reach.
    let tight=select((1.-smoothstep(1.3,2.6,line.start.z))*(1.-broad),0.,fast);
    let steps=select(i32(round(mix(28.,15.,coarse)))+i32(27.*tight),8,fast);
    let first=mix(max(0.04,0.35*w_pixel),0.02,tight);
    var end=first;
    let bend=bank_bend(line)*smoothstep(2.,6.,line.start.z);
    if bend!=0. {
        ray=normalize(ray-col*(2.*line.turn.z*bend/dot(col,col)));
        line=water_line(p,ray);
    }
    // The prefiltered shore takes over at a camera depth of 24 m.
    // A forward ray cannot get back inside that plane.
    let limited=broad>=1. && line.turn.z>0.;
    let limit=select(1e8,max(0.,24.-line.start.z)/max(1e-5,line.turn.z),limited);
    if ray.y>0. && ssr_fade>0. {
        for(var j=0;j<steps && start<limit;j++) {
            end=min(end,limit);
            let q=water_point(line,end);
            if q.z<=near || any(q.xy<=vec2f(0.)) || any(q.xy>=vec2f(1.)) { break; }
            let fast_depth=fast || ssr_fade<0.15 || (broad>0.85 && end>6.);
            let z=water_meets(q.xy,end,fast || (coarse>0.5 && end>3.) || (broad>=1. && end>6.));
            let after=z*q.z-near;
            if after>=0. && (before<0. || after<z*(end-start)) {
                let t=water_cross(line,start,end,before,after,refine,fast_depth);
                let h=water_point(line,t);
                var sample_z=0.;
                if fast_depth { sample_z=behind_depth(h.xy); } else { sample_z=water_depth(h.xy); }
                let hit=unproject(h.xy,max(sample_z,1e-9))-p;
                // At a silhouette the foreground depth can lie between our
                // steps. Centre the cone on the ray at that depth. Some of
                // its area can still see the object even if the middle misses.
                let along=dot(hit,ray);
                if along>0. {
                    let across=length(hit-ray*along);
                    let pixel=h.z*frame.focus.w*frame.viewport.w;
                    let core=max(2.*pixel,0.002*t);
                    let width=max(core,2.*spread.x*along);
                    let allowed=max(0.12*abs(h.z-near/max(sample_z,1e-9)),across);
                    let share=1.-smoothstep(0.5*width,width,allowed);
                    if share>0. && hit.y>=-width && dot(hit,n)>=-width {
                        let centre=water_point(line,along);
                        let size=min(ellipse*along/centre.z,vec2f(0.055,0.020));
                        let covered=water_cone_integrate(centre.xy,p,ray,centre.z,size.x,size.y,fast);
                        let close=1.-broad*smoothstep(12.,24.,centre.z);
                        if covered.a<1. {
                            reflected=mix(vec4f(0.,0.,0.,1.),covered,close*share*ssr_fade);
                            break;
                        }
                    }
                }
                if tight>0. && before<0. && after>z*(end-start) {
                    let join=water_gap(line,p,start,end,before,z);
                    if join.a>0. {
                        reflected=mix(vec4f(0.,0.,0.,1.),vec4f(join.rgb,0.),ssr_fade);
                        break;
                    }
                }
            }
            before=after;
            start=end;
            let grow=mix(0.32,0.58,coarse);
            let cap=mix(0.32,0.72,coarse);
            let knee=mix(3.5,1.5,coarse);
            let step=select(
                select(min(0.06+grow*end,cap+mix(0.46,0.75,coarse)*max(0.,end-knee)),0.20+0.90*end,fast),
                select(mix(0.48,0.85,coarse)*end,1.25*end,fast),
                end>16.
            );
            let close=tight*(1.-smoothstep(0.5,0.9,end));
            end+=mix(step,first,close);
        }
    }
    // The unresolved part of the cone sees distant land and sky.
    let bank_w=select(0.,max(broad,1.-ssr_fade),has_bank);
    if !fast && reflected.a>0.001 && ray.y<0.32+2.*spread.x {
        let hc=water_point(line,150.);
        if hc.z>near && (abs(hc.x-0.5)<0.54 || bank_w>0.) {
            var distant=vec4f(0.,0.,0.,1.);
            if bank_w>0. {
                let radius=clamp(ellipse.yx,vec2f(0.004),vec2f(0.065,0.14));
                distant=water_bank(hc.xy,radius);
            }
            if bank_w<1. {
                if reflected.a>=0.999 {
                    let sharp=water_cone_integrate(hc.xy,p,ray,0.,ellipse.x,ellipse.y,true);
                    distant=mix(sharp,distant,bank_w);
                } else {
                    distant=mix(vec4f(0.,0.,0.,1.),distant,bank_w);
                }
            }
            let share=reflected.a*(1.-smoothstep(0.22+spread.x,0.32+2.*spread.x,ray.y));
            reflected+=share*vec4f(distant.rgb,distant.a-1.);
        }
    }
    var light=reflected.rgb;
    if reflected.a>0. {
        light+=reflected.a*sky_smeared(p,sky_ray,spread.x);
    }
    return light;
}
fn water_reflect_vis(
    p:vec3f,n:vec3f,env:WaterReflectCone,w_pixel:f32,through:vec3f,mirror_vis:f32,
) -> vec3f {
    return mix(through,water_reflect_light(p,n,env,w_pixel,mirror_vis),env.open);
}
/// Bilaterally upsample the half-resolution reflection target respecting camera range
/// and surface normal, falling back to full-resolution tracing on sharp high-contrast
/// calm-mirror silhouettes, ultra-close smooth reflections, and thin strips without
/// half-res coverage.
fn water_reflect_sampled(
    p:vec3f,n:vec3f,env:WaterReflectCone,uv:vec2f,range:f32,step_max:f32,lift:f32,w_pixel:f32,through:vec3f,mirror_vis:f32,
) -> vec3f {
    let level=frame.picture.water_mirrors_and_shadows;
    if level<=1u || frame.settings.y<=1.5 {
        return mix(through,sky_smeared(p,env.sky_ray,env.spread.x),env.open);
    }
    let hdim=(textureDimensions(behind_z)+vec2u(1u))/2u;
    let stride=(hdim.x+15u)&(~15u);
    if arrayLength(&water_half)>=stride*hdim.y && lift<=0. && !(range<3. && env.spread.x<0.004) {
        let hf=uv*vec2f(hdim)-0.5;
        let h0=vec2i(floor(hf));
        let f=fract(hf);
        let hmax=vec2i(hdim)-1;
        var sum=vec3f(0.);
        var w_sum=0.;
        var l_min=1e9;
        var l_max=0.;
        var align_min=1.;
        var n_ok=0u;
        let rippled=smoothstep(0.003,0.025,env.spread.x);
        let min_align=mix(0.99,0.70,rippled);
        let norm_pow=mix(20.,4.,rippled);
        let r_tol=max(3.5*step_max,max(0.03*range,0.05));
        for(var i=0u;i<4u;i++) {
            let off=vec2i(i32(i&1u),i32(i>>1u));
            let q=clamp(h0+off,vec2i(0),hmax);
            let packed=water_half[u32(q.y)*stride+u32(q.x)];
            let bv=unpack2x16float(packed.y);
            if bv.y>0.5 {
                let rg=unpack2x16float(packed.x);
                let rgb=vec3f(rg,bv.x);
                let nxz=unpack2x16float(packed.z);
                let rs=unpack2x16float(packed.w);
                let dr=abs(rs.x-range);
                let ny=sqrt(max(0.,1.-nxz.x*nxz.x-nxz.y*nxz.y));
                let align=dot(n,vec3f(nxz.x,ny,nxz.y));
                if dr<r_tol && align>min_align {
                    let b=select(1.-f,f,off==vec2i(1));
                    let bw=max(b.x*b.y,1e-4)*exp2(-dr/(0.6*r_tol))*pow(saturate(align),norm_pow);
                    sum+=rgb*bw;
                    w_sum+=bw;
                    let lum=dot(rgb,vec3f(0.2126,0.7152,0.0722));
                    l_min=min(l_min,lum);
                    l_max=max(l_max,lum);
                    align_min=min(align_min,align);
                    n_ok+=1u;
                }
            }
        }
        let sharp_edge=env.spread.x<0.012 && align_min>0.996 && n_ok>=2u && (l_max-l_min)>0.28*(0.15+l_max);
        if n_ok>0u && w_sum>1e-4 && !sharp_edge {
            return mix(through,sum/w_sum,env.open);
        }
    }
    return mix(through,water_reflect_light(p,n,env,w_pixel,mirror_vis),env.open);
}

fn water_reflect_aniso(p:vec3f,n:vec3f,toward:vec3f,view:vec3f,var_uc:vec2f,cone_var_uc:vec2f,w_pixel:f32,through:vec3f) -> vec3f {
    let env=water_reflect_cone(n,toward,view,var_uc+cone_var_uc);
    return water_reflect_vis(p,n,env,w_pixel,through,1.);
}

fn water_reflect(p:vec3f,n:vec3f,toward:vec3f,hidden:f32,w_pixel:f32,clip_xy:vec2f) -> vec3f {
    let view=normalize(frame.eye.xyz-p);
    return water_reflect_aniso(p,n,toward,view,vec2f(hidden),vec2f(0.),w_pixel,vec3f(0.));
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

/// Resolved physical wind-wave elevation (m) matching `oxel_hydro::sea::wind_sea::WindSea::eval`,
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
    if w.cut { return Ripples(vec2f(0.),vec2f(0.),0.,vec2f(0.)); }
    if w.sheet.thickness>0. { return sheet_ripples(w); }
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
    var hidden_uc=vec2f(0.);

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
        // Conservative lower bound on pixel-footprint singular value: when even the longest
        // short wave (k_min = 18.75 rad/m) exceeds the Nyquist cutoff `ps2 >= 1.58`, all 24
        // short waves are identically zero and stay in `hidden_uc`.
        let step_min=abs(determinant(w.steps))*inverseSqrt(max(dot(w.steps[0],w.steps[0])+dot(w.steps[1],w.steps[1]),1e-12));
        if !fast && sub_uc.x+sub_uc.y>1e-7 && 18.75*step_min<1.257 {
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
            let step_u=vec2f(dot(dir,w.steps[0]),dot(dir,w.steps[1]));
            let step_c=vec2f(dot(cross_w,w.steps[0]),dot(cross_w,w.steps[1]));
            let world_uc=vec2f(dot(dir,world_xz),dot(cross_w,world_xz));
            var slope_uc=vec2f(0.);
            let wave_limit=select(select(select(24u,18u,84.9*step_min>=1.257),12u,51.0*step_min>=1.257),6u,30.9*step_min>=1.257);
            for(var j=0u;j<24u && j<wave_limit;j++) {
                let sw=SHORT_WAVES[j];
                let dp=sw.x*step_u+sw.y*step_c;
                let ps2=dot(dp,dp);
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
                let phase=dot(sw.xy,world_uc)-(k2*inv_k)*drift+sw.w;
                let s_amp=sqrt(2.*v_tot);
                slope_uc+=(-seen*s_amp*sin(phase)*inv_k)*sw.xy;
                cone_var_uc+=(1./12.)*min(ps2,6.25)*s2*v_uc;
            }
            slope+=slope_uc.x*dir+slope_uc.y*cross_w;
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

    let rings=drops_ring(w.p,w.depth,pixel);
    slope+=rings.slope;
    hidden_uc+=vec2f(rings.hidden);
    return Ripples(slope,hidden_uc,0.5*(hidden_uc.x+hidden_uc.y),cone_var_uc);
}
/// On a fall, looking up a pattern on the horizontal plane pulls it
/// down the whole drop. Use metres across the sheet and down it. A cut
/// through standing water has neither running texture nor surface foam.
fn sheet_across(n:vec3f)->vec2f {
    return select(vec2f(1.,0.),vec2f(0.,1.),abs(n.x)>abs(n.z));
}
fn sheet_uv(w:Water)->vec2f {
    let q=fine(w.p);
    return vec2f(dot(sheet_across(w.n),q.xz),-q.y);
}
/// Across a ledge, the horizontal discharge per metre gives the
/// thickness at the falling speed. The turbulent layer spreads on both
/// sides, approximately as the square root of head (Water 13, 1593).
fn falling_sheet(w:Water)->FallingSheet {
    let along=sheet_across(w.n);
    let axis=along.yx*sign(w.n.xz);
    let fraction=fract(dot(fine(w.p).xz/CELL-0.5,axis));
    let drop=CELL*fraction*dot(w.n.xz,axis)/max(0.01,w.n.y);
    return sheet_after(w,max(0.,dot(w.n.xz,w.flow)),drop);
}
fn sheet_after(w:Water,normal_flow:f32,drop:f32)->FallingSheet {
    let along=sheet_across(w.n);
    let g=max(frame.ripples[2].z,0.01);
    let speed=sqrt(normal_flow*normal_flow+2.*g*drop);
    let flow=smoothstep(0.,0.3,normal_flow);
    let q=w.depth*normal_flow;
    let h=pow(q/1.85,2./3.);
    let phi=1.24*pow(q,0.43)/(16.06*sqrt(g));
    let spread=4.*phi*sqrt(h)*max(sqrt(2.*(drop+h))-2.*sqrt(h),0.);
    let thick=mix(w.depth*w.n.y,q/max(0.01,speed),flow);
    let air=flow*spread/max(0.001,spread+thick);
    return FallingSheet(vec2f(dot(w.flow,along),speed*flow),thick,air);
}
/// Trace across the ledge and back up the drop under constant
/// acceleration for the same elapsed time as the foam and ripples.
fn sheet_from(w:Water, seconds:f32)->vec2f {
    let g=max(frame.ripples[2].z,0.01);
    return sheet_uv(w)-w.sheet.flow*seconds+vec2f(0.,0.5*g*seconds*seconds);
}
fn sheet_ripples(w:Water)->Ripples {
    var r=Ripples(vec2f(0.),vec2f(0.),0.,vec2f(0.));
    let speed=w.sheet.flow;
    let strength=smoothstep(0.1,2.,length(speed));
    if strength<=0. { return r; }
    // Two overlapping intervals carry the eddies with the local flow,
    // including its acceleration down the drop.
    let period=0.5;
    for(var k=-2;k<=1;k++) {
        let l=CELL*exp2(f32(k));
        let a=(0.038+0.06*w.sheet.air)*strength*exp2(0.20*f32(k));
        let seen=smoothstep(3.,8.,l/w.pixel);
        r.hidden+=NOISE_STEEP*a*a*(1.-seen*seen);
        if seen<=0. { continue; }
        for(var j=0;j<2;j++) {
            let t=fract(frame.settings.z/period+0.5*f32(j))-0.5;
            let weight=1.-smoothstep(0.,0.5,abs(t));
            let q=sheet_from(w,t*period);
            r.slope+=a*weight*seen*ripple_at(vec3f(q.x,0.,q.y),k).xz;
        }
    }
    r.hidden_uc=vec2f(r.hidden);
    return r;
}
fn sheet_normal(n:vec3f, slope:vec2f)->vec3f {
    let along=sheet_across(n);
    let across=vec3f(along.x,0.,along.y);
    return normalize(n-across*slope.x+vec3f(0.,slope.y,0.));
}
/// Rain leaves less water on the ground than its crumbs are high, by this much as on
/// fields that nobody tills (Zobeck and Onstad 1987).
const CRUMBS_M=0.006;
const ROAD_TEXTURE_M=0.0005;
/// Share of the ground that shallow water hides: what fills the hollows of the ground's
/// sub-cell relief between vertices, from a quarter metre wide down to a centimetre.
/// Dense asphalt has 0.4 to 0.6 mm of mean texture depth (FHWA-HRT-14-065,
/// table 3). Rain first fills gaps in the aggregate. Treat that texture as
/// unresolved instead of putting open pools the size of soil clods on the road.
fn water_stands(p:vec3f, depth:f32, pixel:f32, soil:f32, paved:f32)->f32 {
    let road=smoothstep(0.5*ROAD_TEXTURE_M,1.5*ROAD_TEXTURE_M,depth);
    if paved>=1. { return road; }
    let rain_crumbs=CRUMBS_M*frame.weather[2].z;
    let shore_crumbs=0.008*soil*(1.-paved);
    let crumbs=max(rain_crumbs,shore_crumbs);
    if crumbs<=1e-5 { return mix(1.,road,paved); }
    let over=depth/crumbs;
    if over>3. { return mix(1.,road,paved); }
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
    return mix(mix(share,shore,known),road,paved);
}
/// Measured ring waves of 2–3 mm drops peak near 200 radians/m.
/// With gravity and surface tension the group travels at 0.182 m/s
/// and the crests at 0.252 m/s. Fade the packet before it leaves the
/// four cells around the pixel.
const RING_S=0.42;
fn drops_ring(p:vec3f, depth:f32, pixel:f32)->Ripples {
    var out=Ripples(vec2f(0.),vec2f(0.),0.,vec2f(0.));
    let rate=drops_land();
    if rate<=0. || fall_misses(p-frame.eye.xyz,frame.falls[2].w) { return out; }
    // A film as thin as the drops has no waves.
    let free=smoothstep(0.0005,0.003,depth);
    let g_root=clamp(frame.ripples[2].w,0.35,2.5);
    let k_m=200.*g_root;
    let speed=sqrt(g_root);
    let seen=smoothstep(2.5,6.,6.2831853/(k_m*pixel));
    const LAYERS=4;
    let odds=rate*DROPS_CELL*DROPS_CELL*RING_S/f32(LAYERS);
    if seen>0. {
        let q=fine(p).xz;
        let base=floor(q/DROPS_CELL-0.5);
        let spread=0.018/g_root;
        for(var layer=0;layer<LAYERS;layer++) { for(var k=0;k<4;k++) {
            let drop=drop_lands(base+vec2f(f32(k&1),f32(k>>1u)),u32(layer),RING_S,odds);
            if drop.w>=1. { continue; }
            let off=q-drop.xy;
            let r=length(off);
            let t=RING_S*drop.z;
            let x=r-0.182*speed*t;
            if abs(x)>2.5*spread { continue; }
            let crest=cos(k_m*(r-0.252*speed*t));
            let life=smoothstep(0.,0.03,t)*(1.-smoothstep(0.27,RING_S,t));
            let steep=0.12*life*inverseSqrt(1.+(t/0.07)*(t/0.07));
            let envelope=exp(-x*x/(spread*spread))*smoothstep(0.,0.004/g_root,r);
            out.slope+=(steep*envelope*crest/max(r,1e-4))*off;
        } }
        out.slope*=free*seen;
    }
    // Integrating pi * radius * slope² over radius and age gives this
    // variance on each axis for one drop per square metre per second.
    out.hidden=7.14e-7*rate*free*free*(1.-seen*seen*min(1.,1./odds));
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
    let near=smoothstep(3.,8.,0.07/pixel);
    let field=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/RAFTS.z,21.5)*(1./32.),0.);
    let raft=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.05*field.xz)/RAFTS.y,3.5)*(1./32.),0.);
    var shred=vec4f(0.);
    if seen.x>0. {
        shred=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.02*raft.xz)/RAFTS.x,11.5)*(1./32.),0.);
    }
    var fine=vec4f(0.);
    if near>0. {
        fine=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.006*shred.xz)/0.07,0.5)*(1./32.),0.);
    }
    let clumps=0.75*(field.w*seen.z+raft.w*seen.y)+(0.45+0.3*churned)*shred.w*seen.x+0.4*churned*fine.w*near;
    let haze=0.35*churned*whole*whole;
    let rest=(whole-haze)/(1.-haze);
    let odds=rest/(1.-rest)*exp(1.1*clumps);
    let share=odds/(1.+odds);
    // Its threads are bent at every size (weighted by visibility so skipped octaves fade smoothly).
    let bend=0.028*raft.xz+0.009*seen.x*shred.xz+0.002*near*fine.xz;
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
    let uneven=clamp(1.+0.45*seen.x*shred.w,0.4,2.);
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
fn water_milk(w:Water)->f32 {
    return (w.milk+FOAM_HANGS*w.churned*w.foam)*smoothstep(0.,BUBBLE_M,w.depth);
}
/// How far down a wash carries them, by assumption: a wheel's radius and some.
const BUBBLES_DEEP_M=0.5;
/// Volume share of bubbles that are still below the surface.
fn water_bubbles(w:Water)->f32 { return w.air*(1.-exp(-max(w.depth,0.)/BUBBLES_HANG_M)); }
/// Clouds of air and silt that lie under a place of the surface: their light, and
/// the share that they let through of what comes from below them.
fn water_clouds(w:Water, n:vec3f)->vec4f {
    if w.cut { return textureSampleLevel(behind_clouds,behind_sampler,w.uv,0.); }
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
    if w.cut { return vec4f(0.); }
    // A foam map can outlive the wash. As the film drains below one
    // bubble diameter, the rafts break on the grains underneath.
    let left=smoothstep(0.,BUBBLE_M,w.depth);
    let raft=water_rafts(w);
    return vec4f(raft.xyz*left,raft.w);
}
fn water_rafts(w:Water)->vec4f {
    // Bubbles below the surface, of which a fifth has come up as foam.
    let risen=1.-exp(-0.2*1.5*w.air*max(w.depth,0.)/BUBBLE_M);
    if w.sheet.thickness>0. {
        // Air on a falling sheet travels with the liquid. It cannot
        // rise to the same point as all the bubbles in the column.
        let cover=min(1.-(1.-w.foam)*(1.-w.sheet.air)*(1.-w.air),0.94);
        if cover<0.004 { return vec4f(0.); }
        let period=0.5;
        var foam=vec4f(0.);
        for(var j=0;j<2;j++) {
            let t=fract(frame.settings.z/period+0.5*f32(j))-0.5;
            let weight=1.-smoothstep(0.,0.5,abs(t));
            // The jet tears the rafts into narrower, elongated streaks.
            let size=vec2f(7.,2.4);
            let q=sheet_from(w,t*period)*size;
            let steps=mat2x2f(w.fall[0]*size,w.fall[1]*size);
            foam+=weight*foam_at(q,cover,steps,0.,max(0.65,w.churned));
        }
        return foam;
    }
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
    let share=min(risen,0.94)*(1.-smoothstep(0.88,0.97,kept.x));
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
