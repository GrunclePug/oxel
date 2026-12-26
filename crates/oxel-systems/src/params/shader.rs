//! Parameters that a shader reads by name.
//!
//! A struct with `params!` becomes a struct in WGSL. A number has the name of its path there,
//! with `_` for whatever is no letter: `finish/contrast` is `picture.finish_contrast`. So nobody
//! counts places in a buffer, and a shader that reads a name which is gone does not compile.
//!
//! ```
//! use oxel_systems::{params, params::{shader, unit}};
//! params! {
//!     #[derive(Clone, Debug)]
//!     pub struct Water {
//!         /// How long foam stays white.
//!         pub lasts: f64 = 4., "foam lasts" [0.0..=60., "s"];
//!         /// Waves that a shader adds up.
//!         pub waves: u32 = 6, "waves" [1.0..=12.];
//!         /// Light that the bed sends back.
//!         pub net: bool = true, "net of light";
//!     }
//! }
//! assert_eq!(
//!     shader::wgsl::<Water>("Water"),
//!     "struct Water { foam_lasts: f32, waves: u32, net_of_light: u32, }"
//! );
//! let mut words = vec![];
//! shader::words(&Water::default(), &mut words);
//! assert_eq!(words, [4f32.to_bits(), 6, 1, 0]);
//! ```
//!
//! Numbers are in SI, as everywhere. A switch is 0 or 1, and a choice counts from 0.
use super::{Kind, Part, Row, Tuned, Value, walk};
use std::fmt::Write;

/// The struct for a shader. Each value has four bytes, so it fits a buffer of uniforms.
pub fn wgsl<T: Part + Clone + Default>(name: &str) -> String {
    let mut text = format!("struct {name} {{ ");
    walk(
        &mut Tuned::<T>::default(),
        &mut String::new(),
        "",
        &mut |row| {
            text.extend(row.path.chars().map(|c| match c {
                c if c.is_ascii_alphanumeric() => c,
                _ => '_',
            }));
            write!(text, ": {}, ", kind(&row)).expect("a string takes everything");
            None
        },
    );
    text.push('}');
    text
}
fn kind(row: &Row<&str>) -> &'static str {
    match row.kind {
        Kind::Number => "f32",
        Kind::Whole if row.spec.range[0] < 0. => "i32",
        _ => "u32",
    }
}
/// Its bytes, in place of what was in `out`. They end where a block of 16 bytes does.
pub fn words<T: Part + Clone>(of: &T, out: &mut Vec<u32>) {
    out.clear();
    walk(
        &mut Tuned::new(of.clone()),
        &mut String::new(),
        "",
        &mut |row| {
            out.push(match row.now {
                Value::Number(x) => match kind(&row) {
                    "f32" => (x as f32).to_bits(),
                    "i32" => (x as i32).cast_unsigned(),
                    _ => x as u32,
                },
                Value::Switch(on) => u32::from(on),
                Value::Choice(name) => {
                    let at = row.options().iter().position(|o| *o == name);
                    at.expect("the list has every one") as u32
                }
            });
            None
        },
    );
    out.resize(out.len().next_multiple_of(4).max(4), 0);
}
