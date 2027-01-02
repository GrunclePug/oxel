//! Draws all things of `oxel_bodies::props` on the graphics card for `oxel-ground-render`.
mod cut;
pub mod finish;
mod show;

pub use oxel_bodies::props::Settings;
pub use show::{Props, detail_pixels};

#[cfg(test)]
mod tests {
    use super::finish;
    use oxel_bodies::props::{Kind, kinds, model};

    #[test]
    fn every_embedded_model_has_valid_textures() {
        for kind in kinds::all() {
            check(kind);
        }
    }
    fn check(kind: &Kind) {
        let name = kind.name;
        let mesh = model::mesh(kind.glb).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        let tex = finish::finish(kind.glb).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        let wide = tex.base[0].width();
        assert!((64..=1024).contains(&wide), "{name}: images of {wide}");
        assert_eq!(tex.fine[0].width(), wide, "{name}: fine size");
        assert!(
            mesh.ball.1 > 0. && !mesh.indices.is_empty(),
            "{name}: empty mesh"
        );
    }
}
