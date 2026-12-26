fn style_clouds(ray:vec3f, clear:vec3f, cloud:vec4f)->vec3f { return clear*cloud.a+cloud.rgb; }
