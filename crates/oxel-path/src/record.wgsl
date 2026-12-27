fn record_at(hit:RayIntersection)->u32 {
    let key=hit.instance_custom_data;
    let face=hit.primitive_index>>((key>>21u)&1u);
    return (key&0x1fffffu)*4u + face*select(2u,5u,(key&0x400000u)!=0u);
}
fn face_material(hit:RayIntersection,at:u32)->Surface {
    let local=unpack4x8snorm(records[at]).xyz;
    let face=(transpose(hit.world_to_object)*local).xyz;
    let n=face*inverseSqrt(max(dot(face,face),1e-20));
    let root=unpack4x8unorm(records[at+1]).rgb;
    return Surface(n,root*root);
}
