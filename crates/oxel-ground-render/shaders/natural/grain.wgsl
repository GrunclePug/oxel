fn style_grain(albedo:vec3f, light:vec3f) -> vec3f {
    return (albedo+0.03)*light*0.318309886;
}
