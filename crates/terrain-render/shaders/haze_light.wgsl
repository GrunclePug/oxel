/// Light with an asymmetry g, per steradian, into a turn with this cosine.
fn haze_lobe(g:f32, mu:f32)->f32 {
    return (1.-g*g)/(12.5663706*pow(1.+g*g-2.*g*mu,1.5));
}
/// Shares of dust, mist and snow. Each power stands for one more turn. Light
/// that only bends around a speck counts as light that passed it, both here
/// and in how much a puff covers. Snow has an asymmetry of 0.78 with that light
/// (Raisanen and others 2015) and drops have 0.86. Half of it goes ahead, so
/// what the ice and the water turn themselves has twice that less one.
fn haze_phase(kinds:vec3f, mu:f32, turns:f32)->f32 {
    return kinds.x*(0.4*0.0795775+0.6*haze_lobe(pow(0.62,turns),mu))
          +kinds.y*haze_lobe(pow(0.72,turns),mu)+kinds.z*haze_lobe(pow(0.55,turns),mu);
}
/// Light that turned once on its way to the eye, light that turned more often,
/// and the share of that which each further turn passes on. `cloud` holds the
/// optical depth to the sun and along the whole ray, and how short the way out
/// of the cloud is against that ray. A low sun that shines along a trail has a
/// long way through it, but its light gets out sideways. The closed form
/// follows light traced through long trails, round ones and banks of several
/// puffs, with a depth of 0.3 to 8 straight down and the sun 5 to 60 degrees
/// high from every side, to 13 % (rms over nine eyes). Without the way out it
/// was up to 2.8 times too bright under a sun of 5 degrees. One turn alone is
/// up to seven times too dark. It takes the place of the octaves of Wrenninge
/// (2013).
fn haze_turns(kinds:vec3f, mu:f32, cloud:vec3f)->vec3f {
    let once=haze_phase(kinds,mu,1.)*exp(-cloud.x);
    let out=clamp(cloud.z,0.03,1.);
    let meets=1.-exp(-0.735*cloud.y*pow(out,0.357));
    let more=0.74*meets*pow(out,0.744)*(0.76*haze_phase(kinds,mu,2.)+0.24*0.0795775)*exp(-0.282*cloud.x);
    return vec3f(once,more,0.707*meets);
}
