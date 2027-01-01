# oxel-path

A portable temporal antialiasing and upscaling pass for wgpu 30. It takes one
linear HDR sample per input pixel and returns a full-size RGBA16Float texture
before tone mapping. One camera owns one `Temporal`. Drop it when disabled.

The [published wgpu-ffx adapter](https://docs.rs/crate/wgpu-ffx/0.1.0)
for MIT-licensed FidelityFX uses wgpu 29 and precompiled SPIR-V. This workspace
passes wgpu 30 textures and compiles WGSL. Using that release would require a
second, incompatible set of device types or a port. The shader here uses core
wgpu 30 features, with no vendor library or unsafe interop.

## Per picture

1. Use `jitter(frame)` as a right/down projection shift in **render pixels**.
   Vary it even when drawing the same instant. Keep motion free of this shift.
2. Pass the borrowed colour, reverse depth and current-minus-previous motion
   in **output pixels** to `Resolve::resolve`. For untracked overlays, supply a
   reactive mask or put the transmittance of the overlays in colour alpha.
   An opaque transient replaces history without affecting nearby pixels.
3. Supply the gain already applied to light, and signal a reset after a camera
   cut. Changes in either size discard history automatically. Optional normals,
   base colour and roughness are for implementations that need lighting guides.
4. Sample the returned view in the same command stream. Submit the picture
   before encoding the next one. The resolver reuses two full-size pairs of
   colour and reverse depth plus signed sample count (32 bytes per output pixel
   in total). It never copies the input images.

The screen grid stays fixed. Sixteen subpixel positions cover a 4 by 4 grid.
A moving pixel reuses bilinear taps at matching depth, with a shorter history
and colours constrained to the current neighbourhood. A stationary pixel can
keep fractional coverage even when jitter misses an entire wire. A moving
foreground cannot lend samples to the stationary background it uncovers.
At smaller input sizes a tent fills gaps and near-centre measurements carry
more weight. This is a reconstruction filter and cannot restore a feature
missed by every sample.

Run `cargo test -p oxel-path --test upscale_pictures -- --nocapture` on a graphics
adapter for controlled coverage, motion, mask, cut and resize measurements.
The ground renderer also measures convergence against 64 projections.
