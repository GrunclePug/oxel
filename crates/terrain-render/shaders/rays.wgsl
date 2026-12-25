// What rays meet. The graphics card follows them through all that `rays.rs` puts in their way.
@group(0) @binding(25) var casters: acceleration_structure;
const RAYS=true;

/// Zero, or `RAY_MET` and what the shape has with it.
fn ray_meets(p:vec3f, way:vec3f, near:f32, far:f32, what:u32, how:u32)->u32 {
    var ray:ray_query;
    rayQueryInitialize(&ray,casters,RayDesc(how,what,near,far,p,way));
    rayQueryProceed(&ray);
    let met=rayQueryGetCommittedIntersection(&ray);
    return select(0u,RAY_MET|met.instance_custom_data,met.kind!=RAY_QUERY_INTERSECTION_NONE);
}
/// The nearest thing on the way.
fn ray_hit(p:vec3f, way:vec3f, far:f32, what:u32)->RayIntersection {
    var ray:ray_query;
    rayQueryInitialize(&ray,casters,RayDesc(0x11u,what,0.,far,p,way));
    rayQueryProceed(&ray);
    return rayQueryGetCommittedIntersection(&ray);
}
