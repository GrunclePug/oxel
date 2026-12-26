fn style_spray(tint:vec3f, light:vec3f)->vec3f {
    return mix(tint,vec3f(0.95,0.99,1.),0.85);
}
