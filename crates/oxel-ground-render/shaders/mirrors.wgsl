// Single-ray mirror trace for transparent panes and 4x MSAA actor coverage.
// Opaque G-buffer surfaces never call this; they defer to the compute mirror pass.
fn mirror_once(p:vec3f,n:vec3f,way:vec3f,sky:vec3f)->vec3f {
    return reflected_ray(p,n,way,sky,false);
}

fn pane_light(p:vec3f,n:vec3f,way:vec3f)->vec3f {
    return reflected_ray(p,n,way,sky_mirrored(p,way),true);
}

fn reflected_ray(p:vec3f,n:vec3f,way:vec3f,sky:vec3f,pane:bool)->vec3f {
    let finite=mirror_finite(p) && mirror_finite(n) && mirror_finite(way);
    let eye=distance(frame.eye.xyz,p);
    let valid=finite && frame.lens.w<0. && eye<36. && dot(n,n)>0.5 && dot(way,way)>0.5
        && dot(n,way)>0. && (!pane || water_down(p)<=0.);
    let start=p+n*(0.004+0.0002*eye);
    var ray:ray_query;
    var hit:RayIntersection;
    var water:MirrorWater;
    if valid {
        rayQueryInitialize(&ray,casters,RayDesc(0u,mirror_mask(),0.002,MIRROR_REACH,start,way));
        var i=0u;
        for(;i<MIRROR_STEPS;i++){
            if !rayQueryProceed(&ray) {break;}
            if accept(rayQueryGetCandidateIntersection(&ray)) {rayQueryConfirmIntersection(&ray);}
        }
        if i==MIRROR_STEPS {rayQueryTerminate(&ray);}
        hit=rayQueryGetCommittedIntersection(&ray);
        water=mirror_water(start,way,select(hit.t,MIRROR_REACH,hit.kind==RAY_QUERY_INTERSECTION_NONE));
    }
    let miss=!valid || hit.kind==RAY_QUERY_INTERSECTION_NONE;
    let end=select(hit.t,MIRROR_REACH,miss);
    let lake=water.surface;
    // All pixels of a pane take part, including the ones that missed.
    // A miss or a different surface must never donate a texture sample.
    let at=start+way*end;
    let detail=pane && !miss && (hit.instance_custom_data&RAY_IS_GROUND)!=0u && lake.w==0. && eye<8. && end<48.;
    var triangle:RayGround;
    if detail {triangle=ray_triangle(hit);}
    var floor:Surface;
    if pane {floor=pane_ground(triangle,hit,at,way,p,eye);}
    if miss && lake.w==0. {return sky;}
    var light=vec3f(0.);
    if detail {
        floor.colour=reflected_grass(floor.colour,at);
        light=mirror_shade(floor,at,way,triangle.base.n);
    } else if !miss {
        light=mirror_light(hit,at,way);
    }
    var depth=end;
    if lake.w>0. {
        depth=lake.w;
        let back=reflect(way,lake.xyz);
        let top=start+way*depth+lake.xyz*0.008;
        let share=water_over_bed(lake.xyz,way,water.depth);
        if share>0. && back.y>0. && mirror_finite(top) && mirror_finite(back) && dot(back,back)>0.5 {
            rayQueryInitialize(&ray,casters,RayDesc(RAY_ANY,RAY_GROUND|ray_group(0),0.002,48.,top,back));
            rayQueryProceed(&ray);
            if rayQueryGetCommittedIntersection(&ray).kind==RAY_QUERY_INTERSECTION_NONE {
                light=mix(light,sky_mirrored(top,back),share);
            }
        }
    }
    let fade=mirror_fade(eye,depth);
    return mix(light,sky,fade);
}
