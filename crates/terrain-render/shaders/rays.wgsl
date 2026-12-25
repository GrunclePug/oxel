// What rays meet. The graphics card follows them through all that `rays.rs` puts in their way.
@group(0) @binding(25) var casters: acceleration_structure;
const RAYS=true;

fn ray_meets(p:vec3f, way:vec3f, near:f32, far:f32, what:u32, how:u32)->bool {
    var ray:ray_query;
    rayQueryInitialize(&ray,casters,RayDesc(how,what,near,far,p,way));
    rayQueryProceed(&ray);
    return rayQueryGetCommittedIntersection(&ray).kind!=RAY_QUERY_INTERSECTION_NONE;
}
