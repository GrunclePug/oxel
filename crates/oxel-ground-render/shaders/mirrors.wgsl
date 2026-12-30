// Single-ray mirror trace for transparent panes and 4x MSAA actor coverage.
// Opaque G-buffer surfaces never call this; they defer to the compute mirror pass.
struct Surface { n:vec3f, colour:vec3f }
@group(0) @binding(30) var<storage,read> ray_posts:array<LaidPost>;
@group(0) @binding(31) var<storage,read> records:array<u32>;
@group(0) @binding(33) var leaves:texture_2d_array<f32>;
@group(0) @binding(34) var grass:texture_2d<f32>;

const MIRROR_STEPS: u32 = 256u;

fn reflected_grass(ground_colour:vec3f,p:vec3f)->vec3f {
    let uv=grass_uv(p);
    let edge=max(abs(uv.x-0.5),abs(uv.y-0.5));
    let size=textureDimensions(grass);
    if edge>=0.5 || size.x<=1u {return ground_colour;}
    let pos=uv*vec2f(size)-0.5;
    let lo=floor(pos);
    let f=pos-lo;
    let base=vec2i(lo);
    let last=vec2i(size)-vec2i(1);
    var col=vec3f(0.);
    var cover=0.;
    for(var dy=0;dy<2;dy++){
        for(var dx=0;dx<2;dx++){
            let w=select(1.-f.x,f.x,dx==1)*select(1.-f.y,f.y,dy==1);
            let px=clamp(base+vec2i(dx,dy),vec2i(0),last);
            let blade=textureLoad(grass,px,0);
            let high=blade.a+frame.eye.y-p.y;
            if any(blade.rgb>vec3f(0.)) && high>0. && high<2.5 {
                col+=blade.rgb*w;
                cover+=w;
            }
        }
    }
    if cover<=0. {return ground_colour;}
    let fade=1.-smoothstep(0.375,0.5,edge);
    return mix(ground_colour,col/cover,cover*fade);
}

fn reflected_face(hit:RayIntersection,p:vec3f,way:vec3f,crowns:bool)->Surface {
    if (hit.instance_custom_data&RAY_IS_GROUND)!=0u {
        var ground=ray_ground(hit);
        if crowns {ground.colour=reflected_grass(ground.colour,p);}
        return ground;
    }
    if hit.instance_custom_data==0u {return Surface(-way,vec3f(0.18));}
    let at=record_at(hit);
    let face=face_material(hit,at);
    if !crowns {return face;}
    return Surface(face.n,face.colour*page_at(hit,at).rgb);
}

fn mirror_finite(v:vec3f)->bool { return all(v==v) && all(abs(v)<vec3f(1e6)); }

fn mirror_once(p:vec3f,n:vec3f,way:vec3f,sky:vec3f,crowns:bool)->vec3f {
    let finite=mirror_finite(p) && mirror_finite(n) && mirror_finite(way);
    let eye=distance(frame.eye.xyz,p);
    if !finite || frame.lens.w>=0. || eye>=36. || dot(n,n)<=0.5 || dot(way,way)<=0.5 || dot(n,way)<=0. {return sky;}
    let start=p+n*(0.004+0.0002*eye);
    const REACH=48.;
    var ray:ray_query;
    let flags=select(1u,0u,crowns);
    let mask=RAY_GROUND|ray_group(0)|select(0u,RAY_CROWNS,crowns);
    rayQueryInitialize(&ray,casters,RayDesc(flags,mask,0.002,REACH,start,way));
    if crowns {
        var i=0u;
        for(;i<MIRROR_STEPS;i++){
            if !rayQueryProceed(&ray) {break;}
            if accept(rayQueryGetCandidateIntersection(&ray)) {rayQueryConfirmIntersection(&ray);}
        }
        if i==MIRROR_STEPS {rayQueryTerminate(&ray);}
    } else {
        rayQueryProceed(&ray);
    }
    let hit=rayQueryGetCommittedIntersection(&ray);
    let miss=hit.kind==RAY_QUERY_INTERSECTION_NONE;
    let end=select(hit.t,REACH,miss);
    let lake=water_hit(pool_chart,frame.pools,start,way,end);
    if miss && lake.w==0. {return sky;}

    var light=vec3f(0.);
    if !miss {
        let face=reflected_face(hit,start+way*end,way,crowns);
        let outer=faceForward(face.n,way,face.n);
        let nl=max(0.,dot(outer,frame.sun.xyz));
        var sun=0.;
        if nl>0. {sun=nl*frame.sun.w*visibility_at(start+way*end,outer);}
        let above=0.5+0.5*outer.y;
        light=face.colour*0.318309886*(above*frame.ambient.rgb+sun*frame.insolation.rgb);
    }
    var depth=end;
    if lake.w>0. {
        depth=lake.w;
        let back=reflect(way,lake.xyz);
        let top=start+way*depth+lake.xyz*0.008;
        let share=water_share(lake,way,end);
        if share>0. && back.y>0. && mirror_finite(top) && mirror_finite(back) && dot(back,back)>0.5 {
            rayQueryInitialize(&ray,casters,RayDesc(RAY_ANY,RAY_GROUND|ray_group(0),0.002,REACH,top,back));
            rayQueryProceed(&ray);
            if rayQueryGetCommittedIntersection(&ray).kind==RAY_QUERY_INTERSECTION_NONE {
                light=mix(light,sky_mirrored(top,back),share);
            }
        }
    }
    let fade=max(smoothstep(24.,36.,eye),smoothstep(32.,REACH,depth));
    return mix(light,sky,fade);
}
