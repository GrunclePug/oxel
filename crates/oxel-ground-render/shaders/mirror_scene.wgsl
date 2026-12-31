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

// The centre ray and every actor coverage sample must see the same scene.
fn mirror_mask()->u32 {
    return RAY_GROUND|ray_group(0)|RAY_CROWNS|RAY_REFLECTED;
}

fn reflected_face(hit:RayIntersection,p:vec3f,way:vec3f)->Surface {
    if (hit.instance_custom_data&RAY_IS_GROUND)!=0u {
        var ground=ray_ground(hit);
        ground.colour=reflected_grass(ground.colour,p);
        return ground;
    }
    if hit.instance_custom_data==0u {return Surface(-way,vec3f(0.18));}
    let at=record_at(hit);
    let face=face_material(hit,at);
    return Surface(face.n,face.colour*page_at(hit,at).rgb);
}

fn mirror_finite(v:vec3f)->bool { return all(v==v) && all(abs(v)<vec3f(1e6)); }

// The pane must be nearby, but the scenery in it can be across a lake.
// Use the same haze and diffuse sky as a view of those surfaces.
const MIRROR_REACH = 1536.;

// A submerged object shades the view through water. Only the depth
// over the bed decides whether the surface is deep enough to reflect.
struct MirrorWater { surface:vec4f, depth:f32 }

fn on_wave(start:vec3f,way:vec3f,wave:vec4f)->MirrorWater {
    let q=start.xz+way.xz*wave.w;
    let near=(q-frame.pools[0].xy)*frame.pools[0].z;
    let i=select(0,1,any(abs(near-0.5)>vec2f(0.45)));
    let tile=frame.pools[i];
    let at=vec2i((q-tile.xy)*tile.z*vec2f(textureDimensions(pool_chart)));
    return MirrorWater(wave,textureLoad(pool_chart,at,5+i,0).x);
}

// Traverse both level charts in ray order. The pane is within 36 m
// of the eye, well inside even the smaller chart. A ray can cross
// at most 128 rows and 128 columns before leaving either square.
fn mirror_water(start:vec3f,way:vec3f,end:f32)->MirrorWater {
    let none=MirrorWater(vec4f(0.),0.);
    if way.y>=-0.001 || end<=0.005 {return none;}
    let wave=water_hit(pool_chart,frame.pools,start,way,end);
    var best=none;
    if wave.w>0. {
        best=on_wave(start,way,wave);
        if pool_known(start.xz)>0. && pool_known(start.xz+way.xz*wave.w)>0. {return best;}
    }
    if frame.mirror_pools[0].z<=0. {return best;}
    let stop=select(end,wave.w,wave.w>0.);
    let size=vec2i(textureDimensions(pool_chart));
    let positive=way.xz>=vec2f(0.);
    let step=select(vec2i(-1),vec2i(1),positive);
    var entry=0.;
    var above=false;
    for(var i=0;i<2;i++){
        let tile=frame.mirror_pools[i];
        let scale=tile.z*vec2f(size);
        let origin=(start.xz-tile.xy)*scale;
        let speed=way.xz*scale;
        let stride=1./max(abs(speed),vec2f(1e-14));
        var at=vec2i(floor(origin+entry*speed));
        let edge=vec2f(at)+select(vec2f(0.),vec2f(1.),positive);
        var next=abs(edge-origin)*stride;
        for(var j=0;j<256;j++){
            if any(at<vec2i(0)) || any(at>=size) {break;}
            let leave=min(next.x,next.y);
            let cell=textureLoad(pool_chart,at,3+i,0);
            if cell.z>0. {
                // Between two wet cells the ray can pass above the
                // lower one and enter below the next. Check the join
                // against the waves just like a hit within a cell.
                let level=(32.*cell.x+cell.y-start.y)/way.y;
                let t=select(level,max(level,entry),above);
                above=level>=leave;
                if t>=entry && t<leave && t>0.005 && t<stop {
                    if pool_known(start.xz+way.xz*t)>0. {
                        let checked=water_hit_from(pool_chart,frame.pools,start,way,stop,t);
                        if checked.w>0. {return on_wave(start,way,checked);}
                    } else {
                        return MirrorWater(vec4f(0.,1.,0.,t),cell.z);
                    }
                }
            } else {above=false;}
            if leave>=stop {return best;}
            entry=leave;
            let crossed=next<=vec2f(leave);
            at+=select(vec2i(0),step,crossed);
            next+=select(vec2f(0.),stride,crossed);
        }
    }
    return best;
}

fn mirror_light(hit:RayIntersection,p:vec3f,way:vec3f)->vec3f {
    let face=reflected_face(hit,p,way);
    return mirror_shade(face,p,way,face.n);
}
fn mirror_shade(face:Surface,p:vec3f,way:vec3f,geometry:vec3f)->vec3f {
    // A grain may tilt past the horizon. Only the triangle decides
    // which side is up and where the shadow starts.
    let outer=faceForward(geometry,way,geometry);
    let normal=faceForward(face.n,way,geometry);
    let nl=max(0.,dot(normal,frame.sun.xyz));
    var sun=0.;
    if nl>0. {sun=nl*frame.sun.w*visibility_at(p,outer);}
    let light=face.colour*0.318309886*(sky_ambient(normal)+sun*frame.insolation.rgb);
    return style_air(p,light);
}

fn mirror_fade(eye:f32,depth:f32)->f32 {
    return max(smoothstep(24.,36.,eye),smoothstep(0.8*MIRROR_REACH,MIRROR_REACH,depth));
}
