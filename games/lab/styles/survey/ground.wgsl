// A printed topographic sheet: elevation tints, contours each half metre and
// a stronger one every five, soft hill shading, no texture.
fn survey_line(height:f32, steps:f32, every:f32, px:f32)->f32 {
    let at=height/every;
    let width=max(steps/every,1e-5);
    let line=abs(fract(at-0.5)-0.5)/width;
    return (1.-smoothstep(0.6*px,0.6*px+1.,line))*(1.-smoothstep(0.2,0.45,width));
}
fn style_ground(g:Ground)->Material {
    let height=g.p.y+frame.phase.z;
    // How much higher the next pixels are.
    let steps=abs(g.dx.y)+abs(g.dy.y);
    let fine_line=survey_line(height,steps,0.5,0.6);
    let bold_line=survey_line(height,steps,5.,1.4);
    let rise=clamp(height/60.+0.35,0.,1.);
    var tint=mix(vec3f(0.70,0.80,0.58),vec3f(0.93,0.86,0.66),smoothstep(0.1,0.5,rise));
    tint=mix(tint,vec3f(0.78,0.62,0.50),smoothstep(0.5,1.,rise));
    tint=mix(tint,vec3f(0.96,0.97,0.98),g.snow*0.85);
    tint=mix(tint,vec3f(0.86,0.42,0.30),0.55*smoothstep(0.25,0.7,g.packed));
    var out=material(pow(tint,vec3f(2.)),1.,0.,g.n);
    out.ink=max(0.45*fine_line,0.8*bold_line);
    out.kind=SURFACE_GROUND;
    return out;
}
