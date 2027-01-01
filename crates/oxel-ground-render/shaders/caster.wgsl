// Build indices and hit records from the same ordering, including the
// parallel compaction of a crowd into its solid pieces and cutouts.
struct Selection {
    first: u32, count: u32, corner: u32, part: u32, taken: atomic<u32>,
    sides: u32, material: u32, layout_id: u32, stride: u32, colours: array<u32>,
}
@group(0) @binding(0) var<storage,read> indices: array<u32>;
@group(0) @binding(1) var<storage,read> packed: array<u32>;
@group(0) @binding(2) var<storage,read_write> pick: Selection;
@group(0) @binding(3) var<storage,read_write> faces: array<u32>;
@group(1) @binding(0) var<storage,read_write> materials: array<u32>;
@group(1) @binding(1) var<storage,read> coats: array<vec4f>;

fn triple(at:u32)->vec3f {
    return bitcast<vec3f>(vec3u(packed[at],packed[at+1],packed[at+2]));
}
fn uv(at:u32,scale:vec2f)->u32 {
    return pack2x16float(bitcast<vec2f>(vec2u(packed[at+6],packed[at+7]))*scale);
}
fn paint(colour:vec3f,page:u32)->u32 {
    return pack4x8unorm(vec4f(sqrt(max(colour,vec3f(0.))),0.)) | (page<<24);
}
fn write_record(face:u32, ids:vec3u) {
    let at=(ids+pick.corner)*pick.stride;
    let a=at.x;
    let p=triple(a);
    let area=cross(triple(at.y)-p,triple(at.z)-p);
    let normal=area*inverseSqrt(max(dot(area,area),1e-20));
    let textured=(pick.material&0x400001u)!=0u;
    let dst=4u*(pick.material&0x1ffffeu)+face*record_words(pick.material);
    var tiled=0.;
    var colour=vec3f(0.);
    var page=0u;
    switch pick.layout_id {
        case 1u: { colour=(triple(a+6)+triple(at.y+6)+triple(at.z+6))/3.; }
        case 2u: { colour=unpack4x8unorm(packed[a+8]).rgb; }
        case 3u: {
            colour=triple(a+8);
            // A textured part can have a white multiplier even when
            // the map itself is black. Use the prefiltered colour.
            let id=u32(bitcast<f32>(packed[a+15]));
            if id<arrayLength(&pick.colours) && pick.colours[id]!=0u {
                let root=unpack4x8unorm(pick.colours[id]).rgb;
                colour=root*root;
            }
        }
        case 4u: {
            let kind=packed[a+10];
            let coat=(kind&255u)*6u;
            let low=coats[coat];
            let high=coats[coat+1];
            let factor=select(saturate((p.y-low.w)/max(high.w-low.w,0.01)),
                unpack4x8unorm(packed[a+9]).z,coats[coat+3].y>0.);
            colour=mix(low.rgb,high.rgb,factor);
            // Pigment instead of texture coordinates. The inner bark is
            // the same colour on a ray hit as it is from the eye.
            if coats[coat+3].w>0. {
                colour=vec3f(triple(a+6).xy,unpack4x8unorm(packed[a+9]).z);
            }
            let skin=coats[coat+4];
            // The hit record carries a colour per face. Use the mean
            // opening of its corners for the wood down a narrow slot.
            var opening=1.;
            if (kind&256u)!=0u && coats[coat+3].y>0. && (skin.x>=0. || coats[coat+3].w>0.) {
                opening=(unpack4x8unorm(packed[a+9]).w+
                    unpack4x8unorm(packed[at.y+9]).w+unpack4x8unorm(packed[at.z+9]).w)/3.;
            }
            if textured && skin.x>=0. {
                var scale=vec2f(1.);
                if (kind&1024u)!=0u {
                    page=1u+u32(skin.x);
                    // Positive values identify bark. A negative value on a
                    // cutout stores transmission relative to reflectance.
                    tiled=-coats[coat+2].y;
                } else if (pick.material&1u)!=0u {
                    // Metres around and along, and what crowd_bark needs beside them.
                    page=u32(skin.x);
                    colour=low.rgb;
                    tiled=1.;
                    materials[dst+5]=paint(high.rgb*opening,u32(skin.y));
                    materials[dst+6]=pack2x16float(1./max(skin.zw,vec2f(0.001)));
                    materials[dst+7]=pack2x16float(vec2f(p.y,triple(at.y).y));
                    // How tall the copy is over its shape, where its instance does not say so.
                    let tall=bitcast<f32>(pick.colours[0]);
                    materials[dst+8]=pack2x16float(vec2f(triple(at.z).y,tall));
                    materials[dst+9]=pack2x16float(vec2f(low.w,high.w));
                } else {
                    // Match crowd_tile's periodic metres. A branch can share
                    // a mesh with cutouts, so mark individual solid faces.
                    let stem=factor>=0.5;
                    page=u32(select(skin.x,skin.y,stem));
                    scale=vec2f(1.,-1.)/max(0.001,select(skin.z,skin.w,stem));
                    tiled=0.5;
                }
                materials[dst+2]=uv(a,scale);
                materials[dst+3]=uv(at.y,scale);
                materials[dst+4]=uv(at.z,scale);
            }
            colour*=opening;
        }
        default: {}
    }
    materials[dst]=pack4x8snorm(vec4f(normal,tiled));
    materials[dst+1]=paint(colour,page);
}

@compute @workgroup_size(64)
fn expand(@builtin(global_invocation_id) id: vec3u) {
    let i=id.x*3u;
    if i>=pick.count { return; }
    let first=pick.first+i;
    let a=indices[first];
    var out=i*pick.sides;
    if pick.part!=0u {
        let kind=(packed[(pick.corner+a)*11u+10u]>>14u)&3u;
        if kind!=pick.part && !(kind==3u && pick.part==2u && pick.sides==1u) { return; }
        out=atomicAdd(&pick.taken,3u*pick.sides);
    }
    let b=indices[first+1];
    let c=indices[first+2];
    faces[out]=a;
    faces[out+1]=b;
    faces[out+2]=c;
    if pick.sides==2u {
        faces[out+3]=a;
        faces[out+4]=c;
        faces[out+5]=b;
    }
    if pick.material!=0u { write_record(out/(3u*pick.sides),vec3u(a,b,c)); }
}
