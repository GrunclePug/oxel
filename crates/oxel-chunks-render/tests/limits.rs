#[test]
#[ignore = "Vulkan publication calibration"]
fn publication_cost() -> std::io::Result<()> {
    oxel_chunks_render::limits::calibrate(|r| {
        println!(
            "{} {} {} {} {}",
            r.pages,
            r.bytes,
            r.install.as_nanos(),
            r.submit.as_nanos(),
            r.drained.as_nanos()
        )
    })
}
