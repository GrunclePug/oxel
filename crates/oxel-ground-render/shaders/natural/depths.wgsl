/// A camera opens up as it gets darker with depth, by two thirds of the loss.
/// It starts from nothing at the surface, so both halves of a split picture
/// have one exposure.
fn depths_opens(pool:vec4f, over:f32)->f32 {
    let day=water_daylight();
    let left=dot(pool_daylight(pool,over)*day,vec3f(0.2126,0.7152,0.0722))
        /max(dot(day,vec3f(0.2126,0.7152,0.0722)),1e-6);
    return pow(max(left,0.004),-0.67);
}
fn depths_exposure(over:f32)->f32 {
    return depths_opens(pool_at(frame.eye.xz),over);
}
fn style_depths(d:Depths)->vec3f {
    return (d.seen*d.through+d.glow)*depths_exposure(d.over);
}

/// What the underside of the surface mirrors: the bed below it, and what stands or
/// swims before that in the picture. A pixel gathers it from a cone, `spread` wide for
/// every metre, since the ripples in it lean to all sides.
fn depths_mirror(w:Water, ray:vec3f, spread:f32)->vec3f {
    let day=water_daylight();
    let down=max(-ray.y,0.02);
    let deep=max(w.depth,0.);
    // Silt and bubbles on that way are laid over it, see `murk_pool_fs`.
    let m=water_medium(0.,0.,0.);
    let bed=min(deep*max(w.bed.y,0.05)/max(-dot(ray,w.bed),0.02),2.*deep/down);
    var far=bed;
    var color=vec3f(0.);
    // The picture holds the bed only in part, so all of it comes from the ground.
    // What less than a hundredth of the light gets back from is not worth it.
    if min(m.lost.g,m.lost.b)*bed<4.6 {
        let wide=max(w.pixel*(1.+bed/w.range),spread*bed);
        wet_steps=array<vec3f,2>(vec3f(wide,0.,0.),vec3f(0.,0.,wide));
        let p=w.p+ray*bed;
        color=bed_at(p)*exp(-m.fade*(w.p.y-p.y));
    }
    var start=0.;
    var end=0.06;
    var front=true;
    let near=frame.phase.w;
    let most=min(1.25*bed+0.3,30.);
    for(var i=0;i<18 && start<most;i++) {
        let q=water_project(w.p+ray*end);
        if q.z<=near || water_visible(q.xy)<=0. { break; }
        let before=behind_depth(q.xy)*q.z<near;
        if !before && front {
            var lo=start;
            var hi=end;
            for(var k=0;k<5;k++) {
                let mid=0.5*(lo+hi);
                let v=water_project(w.p+ray*mid);
                if behind_depth(v.xy)*v.z>=near { hi=mid; } else { lo=mid; }
            }
            let h=water_project(w.p+ray*hi);
            let hit=unproject(h.xy,max(behind_depth(h.xy),1e-9));
            let miss=length(hit-w.p-ray*hi);
            let sure=(1.-smoothstep(0.1,0.35,miss/(0.2+0.1*hi)))*water_visible(h.xy);
            // Metres over the bed, which is there already.
            let over=dot(hit-w.p,w.bed)+deep*w.bed.y;
            let known=sure*smoothstep(0.04,0.15,over);
            if known>0. {
                // Ripples smear it up and down.
                let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
                let smear=spread*hi*0.5*length(row)/h.z;
                var sum=vec4f(behind_at(h.xy),1.);
                for(var k=-2;k<=2;k++) {
                    let at=h.xy+vec2f(0.,0.5*smear*f32(k));
                    let there=behind_depth(at)*h.z/near;
                    if there>0.7 && there<1.4 { sum+=vec4f(behind_at(at),1.); }
                }
                color=mix(color,sum.rgb/sum.w*exp(-m.fade*max(w.p.y-hit.y,0.)),known);
                far=mix(far,hi,known);
            }
            // It ends there, unless it only passes behind something nearer.
            if sure>0. { break; }
        }
        front=before;
        start=end;
        end+=0.05+0.28*end;
    }
    let even=day*0.31831*water_around(m.shine,ray.y);
    let gain=m.lost-m.fade*ray.y;
    return color*exp(-m.lost*far)+even*(1.-exp(-gain*far));
}
/// Light that the surface sends down to an eye below it: the world above
/// through Snell's window, and around it the bed in a mirror.
fn style_roof(w:Water)->vec3f {
    if w.cut { return behind_at(w.uv); }
    let up=-w.view;
    let ripples=water_ripples(w);
    let g=-w.n.xz/max(w.n.y,0.05)+ripples.slope;
    var n=normalize(vec3f(-g.x,1.,-g.y));
    if w.n.y<0.3 { n=sheet_normal(w.n,ripples.slope); }
    let c=max(dot(up,n),0.001);
    let s2=1.777*(1.-c*c);
    // Ripples finer than a pixel blur the rim of the window.
    let blur=max(3.55*c*sqrt(ripples.hidden)*sqrt(max(1.-c*c,0.)),0.004);
    let ct=sqrt(max(1.-min(s2,1.),0.)+0.25*blur*blur);
    let rs=(1.333*c-ct)/(1.333*c+ct);
    let rp=(c-1.333*ct)/(c+1.333*ct);
    let open=(1.-0.5*(rs*rs+rp*rp))*(1.-smoothstep(1.-blur,1.+blur,s2));
    let mirror=reflect(up,n);
    // A mirror that leans by one degree turns its picture by two.
    var light=(1.-open)*depths_mirror(w,normalize(vec3f(mirror.x,min(mirror.y,-0.01),mirror.z)),2.2*sqrt(ripples.hidden));
    if open>0.001 {
        // The ray in the air, along the surface where there is none left.
        let along=(up-n*c)*1.333;
        let ray=normalize(along+n*max(ct,0.02));
        let k=2.*ripples.hidden*1.2+0.00012;
        let shine=exp((dot(ray,frame.sun.xyz)-1.)/k)/(6.2831853*k);
        light+=open*(water_reflect(w.p,n,normalize(vec3f(ray.x,max(ray.y,0.004),ray.z)),ripples.hidden,w.pixel,w.uv*frame.viewport.xy)
            +frame.insolation.rgb*(frame.sun.w*w.sun*min(shine,900.)));
    }
    let foam=water_foam(w).x;
    return mix(light,0.3*0.31831*water_daylight(),0.9*foam);
}
