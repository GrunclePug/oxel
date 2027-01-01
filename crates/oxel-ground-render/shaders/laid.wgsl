// The ground as rays meet it: laid by the function that also draws it, with its mean colours.

/// Pieces of the ground that rays need anew, as the vertex buffer has them, and with them where
/// they go in `laid_posts`.
struct LaidPiece { place:vec4f, away:vec4f, ids:vec4u }
@group(1) @binding(4) var<storage,read> laid_pieces:array<LaidPiece>;
/// Where each vertex of each piece shows. Those of a piece that lies in its own place are from
/// its corner, all others from the anchor. With them goes the mean colour there.
@group(1) @binding(5) var<storage,read_write> laid_posts:array<LaidPost>;
// A style may leave a texture key for nearby panes in the unused high
// byte. The other rays still read the same three channels as before.
var<private> ground_pattern:u32;
/// The mean colour of the ground around a vertex: what the style shows where a pixel is as wide
/// as the way to the next one. Water over it takes some of the light on its way down and up.
fn mean_colour(a:Post, wide:f32)->vec3f {
    var g=ground_of(land_of(a));
    let rise=-g.n.xz/max(g.n.y,0.1);
    g.dx=wide*vec3f(1.,rise.x,0.);
    g.dy=wide*vec3f(0.,rise.y,1.);
    g.pixel=wide;
    g.label_fit=1.;
    g.snow_fit=1.;
    let m=surface_material(ground_material(rained_on(g)));
    return m.albedo*exp(-2.*max(g.water,0.)*water_medium(0.,0.,0.).absorb);
}
@compute @workgroup_size(17) fn laid_cs(@builtin(global_invocation_id) id:vec3u) {
    let c=laid_pieces[id.y];
    let goes=u32(c.place.w);
    let a=weathered(post_of(PostCorner(id.x,c.place,c.away,c.ids)));
    let corner=select(vec3f(0.),vec3f(c.place.x,0.,c.place.y),goes==c.ids.x);
    let mean=mean_colour(a,c.place.z);
    let colour=pack4x8unorm(vec4f(sqrt(mean),0.)) | (ground_pattern<<24u);
    laid_posts[goes*289u+id.x]=LaidPost(a.point.xyz-corner,colour);
}
