//! The Oxel engine's one opt-in to wgpu's experimental features.
//!
//! wgpu gates its ray queries (`Features::EXPERIMENTAL_RAY_QUERY`, used by
//! the renderer's ray-traced tier) behind a token only an `unsafe` call
//! makes. The workspace forbids unsafe code, so the call lives here, alone,
//! and every other crate keeps `forbid`.

/// The token that lets a device request wgpu's experimental features. Only
/// the renderer's ray-traced tier asks for it, and only to request
/// `Features::EXPERIMENTAL_RAY_QUERY`; the raster tier opens its device with
/// [`wgpu::ExperimentalFeatures::disabled`].
pub fn ray_query_opt_in() -> wgpu::ExperimentalFeatures {
    #[expect(
        unsafe_code,
        reason = "wgpu's experimental features can only be opted into by an unsafe call"
    )]
    // SAFETY: wgpu marks the opt-in unsafe because experimental features may
    // be unsound or change without notice, so calls that are otherwise safe
    // could misbehave. The engine requests only EXPERIMENTAL_RAY_QUERY with
    // it, uses it only in the ray-traced tier behind explicit validation of
    // the adapter's features and limits, keeps the raster tier free of it,
    // and pins wgpu's version, re-checking the feature on every upgrade.
    unsafe {
        wgpu::ExperimentalFeatures::enabled()
    }
}
