// One nearest opaque hit, shaded with this draw's sunlight and sky.
// A single shape group keeps a moving part from appearing twice. Leaves
// require their coverage atlas, so we ask for trunks and branches only.
struct Surface { n:vec3f, colour:vec3f }
@group(0) @binding(30) var<storage,read> ray_posts:array<LaidPost>;
@group(0) @binding(31) var<storage,read> records:array<u32>;

fn reflected_face(hit:RayIntersection,way:vec3f)->Surface {
    if (hit.instance_custom_data&RAY_IS_GROUND)!=0u {return ray_ground(hit);}
    if hit.instance_custom_data==0u {return Surface(-way,vec3f(0.18));}
    return face_material(hit,record_at(hit));
}

fn mirror_light(p:vec3f,n:vec3f,way:vec3f,sky:vec3f)->vec3f {
    let eye=distance(frame.eye.xyz,p);
    if frame.lens.w>=0. || eye>=36. || dot(n,way)<=0. {return sky;}
    let start=p+n*(0.004+0.0002*eye);
    const REACH=48.;
    var ray:ray_query;
    rayQueryInitialize(&ray,casters,RayDesc(1u,RAY_GROUND|ray_group(0),0.002,REACH,start,way));
    rayQueryProceed(&ray);
    let hit=rayQueryGetCommittedIntersection(&ray);
    let miss=hit.kind==RAY_QUERY_INTERSECTION_NONE;
    let end=select(hit.t,REACH,miss);
    let lake=water_hit(pool_chart,frame.pools,start,way,end);
    if miss && lake.w==0. {return sky;}

    var light=vec3f(0.);
    if !miss {
        let face=reflected_face(hit,way);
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
        if share>0. && back.y>0. {
            let blocked=ray_meets(top,back,0.002,REACH,RAY_GROUND|ray_group(0),RAY_ANY);
            if blocked==0u {
                light=mix(light,sky_mirrored(top,back),share);
            }
        }
    }
    let fade=max(smoothstep(24.,36.,eye),smoothstep(32.,REACH,depth));
    return mix(light,sky,fade);
}

const GLAZING_TAPS: u32 = 8u;

fn glazing(p:vec3f,outer:vec3f,way:vec3f,sky:vec3f)->vec3f {
    let eye=distance(frame.eye.xyz,p);
    if frame.lens.w>=0. || water_down(p)>0. || eye>=36. {return sky;}
    // In the cab the reflected interior is close and the glass fills
    // the view. A single ray also suffices in the sky fade.
    let scale=smoothstep(1.8,2.4,eye)*(1.-smoothstep(18.,24.,eye));
    let pixel=0.89*frame.focus.w*frame.viewport.w;
    let spread=scale*sqrt(pixel*pixel+0.25*GLASS_WAVES*GLASS_WAVES);
    // A single centre ray turns the gaps in distant railings into
    // checkerboards. Fixed subpixel taps keep the rails still in motion.
    let taps=array<vec2f,8>(vec2f(-7.,1.),vec2f(7.,-1.),vec2f(-1.,-7.),vec2f(1.,7.),
                            vec2f(-5.,-3.),vec2f(5.,3.),vec2f(-3.,5.),vec2f(3.,-5.));
    var axes=array<vec3f,2>(vec3f(0.),vec3f(0.));
    if spread>0. {axes=ray_sides(way);}
    var sum=vec3f(0.);
    var count=0.;
    var low=1e30;
    var high=0.;
    for(var i=0u;i<GLAZING_TAPS;i++){
        var dir=way;
        if spread>0. {
            let q=(axes[0]*taps[i].x+axes[1]*taps[i].y)*(spread/12.);
            dir=normalize(way+q);
        }
        let light=mirror_light(p,outer,dir,sky);
        sum+=light;
        count+=1.;
        if spread==0. {break;}
        // A pane that sees a fine silhouette needs the other four taps.
        let value=dot(light,vec3f(0.2126,0.7152,0.0722));
        low=min(low,value);
        high=max(high,value);
        if i==3u && high-low<=0.2*high {break;}
    }
    return sum/count;
}
