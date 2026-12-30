/// Lavapipe 25.2 reads the instance of a ray that met nothing and
/// crashes in the bounce. Mesa 26.3 can draw these scenes.
pub fn available(gpu: &oxel_ground_render::Gpu) -> bool {
    let info = gpu.adapter.get_info();
    gpu.rays && !(info.driver == "llvmpipe" && info.driver_info.starts_with("Mesa 25."))
}
