fn cel_plane(uv:vec2f)->vec4f {
    let z=behind_depth(uv);
    return vec4f(unproject(uv,max(1e-7,z)),z);
}
// Ink where depth bends away from the plane through the neighbours.
fn style_finish(uv:vec2f)->vec3f {
    let color=behind_at(uv);
    let d=frame.viewport.zw*max(1.,frame.viewport.y/1000.);
    let c=cel_plane(uv);
    let range=distance(c.xyz,frame.eye.xyz);
    var bend=0.;
    for(var i=0;i<2;i++) {
        let o=select(vec2f(0.,d.y),vec2f(d.x,0.),i==0);
        let a=behind_depth(uv+o);
        let b=behind_depth(uv-o);
        // Reversed depth is linear across a plane.
        bend=max(bend,abs(a+b-2.*c.w)/max(max(a,b),max(c.w,1e-6)));
    }
    let ink=smoothstep(0.012,0.03,bend)*(1.-smoothstep(60.,260.,range));
    let luma=dot(color,vec3f(0.3,0.6,0.1));
    let vivid=max(vec3f(luma)+1.12*(color-luma),vec3f(0.));
    return mix(vivid,vec3f(0.05,0.045,0.08),0.88*ink);
}
