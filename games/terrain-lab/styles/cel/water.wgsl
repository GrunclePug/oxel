// Two flat depths, a foam line along the shore and drifting highlights.
fn style_water(w:Water)->vec3f {
    let under=behind_at(w.uv);
    // Two copies of the pattern drift with the current, half a period apart.
    // Each jumps back while the other one covers it.
    let turn=fract(frame.settings.z*0.25+vec2f(0.,0.5));
    let blend=abs(2.*turn.x-1.);
    let flow=4.*vec3f(w.flow.x,0.,w.flow.y);
    let a=w.p-flow*turn.x;
    let b=w.p-flow*turn.y;
    let n=mix(noise_at(vec3f(a.x,0.35*frame.settings.z,a.z),2,vec3f(0.)).w,
        noise_at(vec3f(b.x,0.35*frame.settings.z,b.z),2,vec3f(0.)).w,blend);
    let deep=smoothstep(0.30,0.32,w.depth+0.05*n);
    let body=mix(vec3f(0.16,0.58,0.62),vec3f(0.05,0.30,0.50),deep)*mix(vec3f(0.62,0.68,0.86),vec3f(1.),w.sun);
    var color=mix(under,body,mix(0.62,0.92,deep));
    let shore=1.-smoothstep(0.016,0.022,abs(w.depth-0.035-0.012*n));
    let spark=max(noise_at(vec3f(a.x,0.5*frame.settings.z,a.z),1,vec3f(0.)).w-2.*blend,
        noise_at(vec3f(b.x,0.5*frame.settings.z,b.z),1,vec3f(0.)).w-2.*(1.-blend));
    let glint=step(1.75,spark)*step(w.pixel,0.06);
    let foam=max(max(shore,glint*w.sun),smoothstep(0.02,0.03,w.air));
    color=mix(color,vec3f(0.95,0.99,1.),clamp(foam,0.,1.)*0.9);
    return mix(under,color,smoothstep(0.,0.006,w.depth));
}
