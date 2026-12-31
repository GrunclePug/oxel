// Single-ray mirror trace for transparent panes and 4x MSAA actor coverage.
// Opaque G-buffer surfaces never call this; they defer to the compute mirror pass.
fn mirror_once(p:vec3f,n:vec3f,way:vec3f,sky:vec3f)->vec3f {
    let finite=mirror_finite(p) && mirror_finite(n) && mirror_finite(way);
    let eye=distance(frame.eye.xyz,p);
    if !finite || frame.lens.w>=0. || eye>=36. || dot(n,n)<=0.5 || dot(way,way)<=0.5 || dot(n,way)<=0. {return sky;}
    let start=p+n*(0.004+0.0002*eye);
    var ray:ray_query;
    rayQueryInitialize(&ray,casters,RayDesc(0u,mirror_mask(),0.002,MIRROR_REACH,start,way));
    var i=0u;
    for(;i<MIRROR_STEPS;i++){
        if !rayQueryProceed(&ray) {break;}
        if accept(rayQueryGetCandidateIntersection(&ray)) {rayQueryConfirmIntersection(&ray);}
    }
    if i==MIRROR_STEPS {rayQueryTerminate(&ray);}
    let hit=rayQueryGetCommittedIntersection(&ray);
    let miss=hit.kind==RAY_QUERY_INTERSECTION_NONE;
    let end=select(hit.t,MIRROR_REACH,miss);
    let water=mirror_water(start,way,end);
    let lake=water.surface;
    if miss && lake.w==0. {return sky;}

    var light=vec3f(0.);
    if !miss {
        light=mirror_light(hit,start+way*end,way);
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
