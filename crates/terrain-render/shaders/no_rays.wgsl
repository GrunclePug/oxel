// For a graphics card that follows no rays by itself.
const RAYS=false;
fn ray_mean(v:f32, p:vec3f)->f32 { return v; }
fn sun_seen(p:vec3f, outer:vec3f, lift:f32, over:f32)->f32 { return unblocked_at(p,outer,over); }
