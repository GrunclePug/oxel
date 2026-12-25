// The water swallows what lies in it in four flat steps.
fn style_depths(d:Depths)->vec3f {
    let far=d.range*(1.+0.06*sin(9.*d.p.x)*sin(7.*d.p.z));
    let step=0.22*smoothstep(1.9,2.,far)+0.24*smoothstep(4.9,5.,far)
        +0.24*smoothstep(9.9,10.,far)+0.30*smoothstep(17.8,18.,far);
    let body=mix(vec3f(0.05,0.30,0.50),vec3f(0.16,0.58,0.62),smoothstep(-0.02,0.02,-d.view.y));
    return mix(d.seen*mix(vec3f(1.),vec3f(0.62,0.86,0.92),0.5*d.solid),body,step);
}
// The window to the sky has a hard, wobbling rim.
fn style_roof(w:Water)->vec3f {
    let n=noise_at(vec3f(w.p.x,0.35*frame.settings.z,w.p.z),1,vec3f(0.)).w;
    let window=smoothstep(0.66,0.665,dot(-w.view,w.n)+0.03*n);
    let spark=step(1.6,noise_at(vec3f(w.p.x,0.5*frame.settings.z,w.p.z),0,vec3f(0.)).w)*step(w.pixel,0.06);
    let sky=style_sky(normalize(vec3f(-w.view.x,max(-w.view.y,0.02),-w.view.z)));
    let rim=smoothstep(0.64,0.645,dot(-w.view,w.n)+0.03*n)-window;
    return mix(mix(vec3f(0.05,0.36,0.48),sky,window),vec3f(0.95,0.99,1.),max(rim,spark*0.6));
}
