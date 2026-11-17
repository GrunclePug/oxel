# Sole-track bake extraction

The unchanged demo build script produced 2,631,231 bytes of `soles.rs` before
WP-0088 extraction, with SHA-256
`f5bdb51951bc4ccc06869feafbf1b80f6a820b2c66bf268923f666f4a8abc5d8`
and FNV-1a 64-bit value `7379498428610215856`.
The regression test (`games/demo/tests/legacy_motion.rs`,
`original_sole_emitter_retains_wp0088_fingerprint`) pins the length and FNV
value independently of the new
implementation. It includes empty tracks for clips on other skeletons.
These figures cover only `bake_sole_tracks`' output. Since stair grounding
(WP-0082), the demo's `soles.rs` also carries a `STAIRS` table and the whole
file is 3,483,642 bytes.

`oxel_anim::bake_sole_tracks(&set, body)` generates the same Rust declarations
for a selected body. Games select their own walking bodies. When generating
several tables, put each returned source in its own module to scope `SOLES`
and `STAIRS`; generate the body-independent `STAIR_MOTION` once at the root
and import it into each module. Clips are matched by skeleton ID, never by body
name.

The second regression test fits the same humanoid skeleton to 1.4 m and
2.1 m, assigns distinct skeleton IDs and clips, and checks that the generated
leg reaches differ by the expected factor of 1.5.
