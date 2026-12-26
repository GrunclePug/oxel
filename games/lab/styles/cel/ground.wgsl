// Flat paint. Two octaves of noise give every border a drawn, uneven edge.
fn style_ground(g:Ground)->Material {
    let wide=noise_at(g.label,4,vec3f(0.)).w;
    let small=noise_at(g.label,2,vec3f(0.)).w;
    let edge=0.16*wide+0.12*small;
    let m=g.mineral;
    var color=vec3f(0.80,0.56,0.27);                                        // sand
    color=mix(color,vec3f(0.50,0.29,0.15),step(0.42,m.z+m.w+edge));         // dirt
    color=mix(color,vec3f(0.30,0.18,0.12),step(0.45,m.w+edge));             // mud
    color=mix(color,vec3f(0.55,0.50,0.43),step(0.62,m.x+edge));             // gravel
    let band=step(0.,sin((g.p.y+frame.phase.z)*2.1+0.7*wide));
    let rock=mix(vec3f(0.66,0.34,0.22),vec3f(0.79,0.48,0.31),band);
    color=mix(rock,color,step(0.5,g.soil+edge));
    if g.paved*(1.-g.soil)>=0.5 {
        let on=marks_at(g.p,g.dx,g.dy);
        color=mix(vec3f(0.17,0.18,0.21),vec3f(0.10,0.11,0.13),max(0.6*on.patched,on.seam));
        color=mix(color,on.colour,on.paint);
    }
    // Dabs of a darker tone instead of texture.
    color*=1.-0.12*step(1.05,small)*step(g.pixel,0.05);
    let print=print_at(g);
    color*=1.-0.3*step(0.18,max(print.y,g.packed-0.45));
    color*=mix(1.,0.62,step(0.55,g.wet+0.4*edge));
    let snow=step(0.5,g.snow+edge);
    color=mix(color,vec3f(0.93,0.96,1.),snow);
    var out=material(color,1.,0.,g.n);
    out.kind=SURFACE_GROUND;
    return out;
}
