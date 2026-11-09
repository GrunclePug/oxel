//! The look prototype (docs/look.md): a stone chamber rendered with scanned
//! and with procedural physically based materials, and in today's palette
//! path for contrast, from a few views and along a slow turn.
//!
//! `oxel look` renders the views, contact sheets, crawl numbers and frame
//! times; `oxel look-maps` turns the fetched scanned materials
//! (`tools/look/fetch_scanned.py`) into the committed maps.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use clap::Args;
use oxel_asset::mesh::{FLAG_EMISSIVE, FLAG_PBR};
use oxel_asset::{
    AnimId, AssetSet, BodyId, MATERIAL_DENSITY, MATERIAL_SIZE, MaterialMaps, MeshData, ModelId,
    PaletteId, Surface,
};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::libm;
use oxel_core::{
    AnimState, Attached, CameraState, Clip, EntityKey, Environment, Fog, Instance, InstanceFlags,
    PointLight, Skinned, Snapshot, Tick,
};
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, Gpu, Image, Look, RenderConfig, Renderer, crawl,
};

/// The canvas size the look is drawn at: a whole 5x of 1920x1080.
pub const WIDTH: u32 = 384;
/// See [`WIDTH`].
pub const HEIGHT: u32 = 216;

/// The surfaces of both material sets, in material-array order.
pub const SURFACES: [&str; 4] = ["stone", "floor", "wood", "metal"];

/// The scanned material each surface uses, from the candidates
/// `tools/look/fetch_scanned.py` fetches, and how many source pixels make
/// one material texel (1K sources down to 512 texels: a 2 m tile at 256
/// texels per metre).
const SCANNED: [(&str, &str); 4] = [
    ("stone", "polyhaven/medieval_blocks_02"),
    ("floor", "ambientcg/PavingStones070"),
    ("wood", "polyhaven/brown_planks_03"),
    ("metal", "polyhaven/rusty_metal_02"),
];

/// Arguments of `oxel look`.
#[derive(Args, Debug)]
pub struct LookArgs {
    /// Output directory for every view, the turn's report and the times.
    #[arg(long, default_value = "target/look")]
    pub out: PathBuf,
    /// GPU adapter: auto, software or part of an adapter name.
    #[arg(long, default_value = "software")]
    pub adapter: AdapterChoice,
    /// The committed material maps (scanned/ and procedural/).
    #[arg(long, default_value = "prototypes/look/materials")]
    pub materials: PathBuf,
    /// The demo's assets, for the woman and her lantern.
    #[arg(long, default_value = "games/demo/assets")]
    pub demo: PathBuf,
    /// Also write each view's contact sheet here.
    #[arg(long)]
    pub sheets: Option<PathBuf>,
    /// Measure pixel crawl on the slow and medium turns.
    #[arg(long)]
    pub crawl: bool,
    /// Measure GPU frame times.
    #[arg(long)]
    pub times: bool,
    /// Put the PNG reference images in this directory beside the renders in
    /// `<out>/reference.png` (local only).
    #[arg(long)]
    pub reference: Option<PathBuf>,
}

/// Arguments of `oxel look-maps`.
#[derive(Args, Debug)]
pub struct MapsArgs {
    /// The fetched sources (`tools/look/fetch_scanned.py`).
    #[arg(long, default_value = "target/look-src")]
    pub src: PathBuf,
    /// Where the scanned maps are written.
    #[arg(long, default_value = "prototypes/look/materials/scanned")]
    pub out: PathBuf,
}

/// Which surfaces a render uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    /// Scanned CC0 materials through the look path.
    Scanned,
    /// Blender-procedural materials through the look path.
    Procedural,
    /// Today's palette path with its 16-texel textures.
    Retro,
}

impl Set {
    /// Every set, in sheet column order.
    pub const ALL: [Self; 3] = [Self::Scanned, Self::Procedural, Self::Retro];

    /// The set's name in file names and reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Scanned => "scanned",
            Self::Procedural => "procedural",
            Self::Retro => "retro",
        }
    }
}

/// Where the woman is: standing in the chamber, or the camera's own body.
#[derive(Clone, Copy, Debug)]
pub enum Who {
    /// Third person: feet and facing (radians about +Y, 0 faces -Z).
    Standing(DVec3, f64),
    /// First person: her arms and lantern in the viewmodel.
    Eye,
}

/// A named view of the chamber.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// File name.
    pub name: &'static str,
    /// The camera.
    pub camera: CameraState,
    /// The woman.
    pub who: Who,
}

const SHE: Who = Who::Standing(DVec3::new(0.4, 0.0, -2.2), 0.35);

/// The views of docs/look.md.
pub fn views() -> Vec<View> {
    let feet = DVec3::new(0.4, 0.0, -2.2);
    let facing = 0.35;
    let rot = DQuat::from_rotation_y(facing);
    vec![
        View {
            name: "wide",
            camera: look_at(DVec3::new(3.3, 2.4, 1.7), DVec3::new(-1.0, 0.9, -5.0)),
            who: SHE,
        },
        View {
            name: "wall",
            camera: look_at(DVec3::new(-2.3, 1.7, -1.4), DVec3::new(-4.0, 1.9, -3.3)),
            who: SHE,
        },
        View {
            name: "third",
            camera: look_at(
                feet + rot * DVec3::new(0.6, 1.9, 2.4),
                feet + DVec3::new(0.0, 1.1, 0.0) + rot * DVec3::new(0.0, 0.0, -2.0),
            ),
            who: SHE,
        },
        View {
            name: "first",
            camera: CameraState {
                pos: DVec3::new(0.3, 1.62, -1.0),
                yaw: 4f64.to_radians(),
                pitch: -6f64.to_radians(),
                ..Default::default()
            },
            who: Who::Eye,
        },
        View {
            name: "door",
            camera: look_at(DVec3::new(-0.6, 1.6, -3.6), DVec3::new(0.5, 1.3, -12.0)),
            who: SHE,
        },
    ]
}

/// A camera at `from` looking at `to`.
fn look_at(from: DVec3, to: DVec3) -> CameraState {
    let d = to - from;
    CameraState {
        pos: from,
        yaw: libm::atan2(-d.x, -d.z),
        pitch: libm::atan2(d.y, (d.x * d.x + d.z * d.z).sqrt()),
        ..Default::default()
    }
}

/// The turns the crawl metric runs (SPEC 8.5's `yaw-slow` and `yaw-medium`
/// speeds), from the middle of the chamber: name, frames, degrees per frame.
const TURNS: [(&str, u32, f64); 2] = [("yaw-slow", 600, 0.05), ("yaw-medium", 300, 0.4)];

fn turn_camera(i: u32, speed: f64) -> CameraState {
    CameraState {
        pos: DVec3::new(0.2, 1.6, 0.6),
        yaw: (3.3 + speed * f64::from(i)).to_radians(),
        ..Default::default()
    }
}

// Asset IDs in the set `chamber` builds: the demo's lantern is model 0, its
// woman body 0 and idle clip 0.
const LANTERN: ModelId = ModelId(0);
const WOMAN: BodyId = BodyId(0);
const IDLE: AnimId = AnimId(0);
const HER: EntityKey = EntityKey(500);
const LAMP: EntityKey = EntityKey(501);

// The demo's carry (games/demo/src/carry.rs): where the lantern's light
// sits from her feet at idle, from the eye in first person, where the
// viewmodel's feet stand, and the lantern in her right hand.
const BODY_LIGHT: DVec3 = DVec3::new(0.1307, 1.2983, -0.4226);
const EYE_LIGHT: DVec3 = DVec3::new(0.18, -0.19, -0.51);
const ARMS: DVec3 = DVec3::new(0.0483, -1.4791, -0.0804);
const IN_HAND: DVec3 = DVec3::new(-0.0889, 0.0165, -0.0366);

/// Light colours in the palette path's units; the look's physically based
/// lights fall off with the inverse square, so they are this many times
/// brighter.
const LOOK_LIGHT: f32 = 6.0;
const TORCH: [f32; 3] = [1.8, 1.0, 0.42];
const LANTERN_LIGHT: [f32; 3] = [1.5, 0.85, 0.4];
const FAR: [f32; 3] = [0.25, 0.32, 0.5];

/// The chamber for `set`: its assets, the materials of the look path, and
/// the static snapshot (the woman and her light are added per view).
///
/// # Errors
///
/// Returns asset and map loading errors.
pub fn chamber(
    set: Set,
    demo: &Path,
    materials: &Path,
) -> anyhow::Result<(AssetSet, Vec<MaterialMaps>, Snapshot)> {
    let names = [
        "body/woman.ron",
        "anim/idle.ron",
        "model/lantern.ron",
        "material/skin.ron",
        "material/brass.ron",
        "material/glow.ron",
        "texture/skin.ron",
        "texture/brass.ron",
        "texture/glow.ron",
        "palette/demo.ron",
    ];
    let mut sources = Vec::new();
    for n in names {
        let path = demo.join(n);
        let text =
            std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        sources.push((n, text));
    }
    let glb_path = demo.join("body/woman.glb");
    let glb = std::fs::read(&glb_path).with_context(|| format!("read {}", glb_path.display()))?;
    let text: Vec<(&str, &str)> = sources.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let mut assets = AssetSet::build_with(&text, &[("body/woman.glb", glb.as_slice())])
        .context("build the demo's woman and lantern")?;
    // The palette path's textures follow the demo's own.
    let retro_base = u32::try_from(assets.textures.len()).context("texture count")?;
    assets.textures.extend([
        crate::hall::stone(),
        crate::hall::flagstones(),
        crate::hall::wood(),
    ]);

    let surface = |m: usize| -> Surface {
        match set {
            Set::Retro if m == 3 => Surface::flat([0.30, 0.29, 0.28]),
            Set::Retro => Surface::textured(retro_base + u32::try_from(m).expect("4"), 16.0),
            _ => Surface {
                flags: FLAG_PBR,
                ..Surface::textured(u32::try_from(m).expect("4"), MATERIAL_DENSITY)
            },
        }
    };
    let (stone, floor, wood, metal) = (surface(0), surface(1), surface(2), surface(3));
    let flame = Surface {
        flags: FLAG_EMISSIVE,
        ..Surface::flat([1.0, 0.55, 0.16])
    };

    let mut meshes: Vec<MeshData> = Vec::new();
    let mut instances = Vec::new();
    let first_model = assets.models.len();
    let mut add = |size: [f32; 3], s: Surface, pos: [f64; 3], yaw_deg: f64, shadow: bool| {
        let model =
            ModelId(u32::try_from(first_model + meshes.len()).expect("few meshes in the chamber"));
        meshes.push(MeshData::cuboid_surfaced(size, s));
        let key = EntityKey(u64::try_from(instances.len()).expect("few") + 1);
        let mut flags = InstanceFlags::STATIC;
        if shadow {
            flags = flags | InstanceFlags::CASTS_SHADOW;
        }
        instances.push(Instance {
            key,
            model,
            pos: DVec3::from_array(pos),
            rot: DQuat::from_rotation_y(yaw_deg.to_radians()),
            scale: 1.0,
            flags,
            fade: 0,
            skinned: None,
        });
    };
    // The chamber: 8 m by 8 m inside, 3.5 m high, x -4..4, z -6..2.
    add([8.8, 0.2, 8.8], floor, [0.0, -0.1, -2.0], 0.0, true);
    add([8.8, 0.3, 8.8], stone, [0.0, 3.65, -2.0], 0.0, true);
    add([0.4, 3.5, 8.8], stone, [-4.2, 1.75, -2.0], 0.0, true);
    add([0.4, 3.5, 8.8], stone, [4.2, 1.75, -2.0], 0.0, true);
    add([8.8, 3.5, 0.4], stone, [0.0, 1.75, 2.2], 0.0, true);
    // The back wall, with a doorway 1.4 m wide and 2.4 m high at x -0.2..1.2.
    add([4.2, 3.5, 0.4], stone, [-2.3, 1.75, -6.2], 0.0, true);
    add([3.2, 3.5, 0.4], stone, [2.8, 1.75, -6.2], 0.0, true);
    add([1.4, 1.1, 0.4], stone, [0.5, 2.95, -6.2], 0.0, true);
    // A wooden lintel and posts in the doorway.
    add([1.6, 0.2, 0.46], wood, [0.5, 2.4, -6.2], 0.0, true);
    add([0.12, 2.4, 0.46], wood, [-0.14, 1.2, -6.2], 0.0, true);
    add([0.12, 2.4, 0.46], wood, [1.14, 1.2, -6.2], 0.0, true);
    // The dark space beyond: a corridor 2.2 m wide, 9 m long.
    add([2.6, 0.2, 9.0], floor, [0.5, -0.1, -10.9], 0.0, true);
    add([2.6, 0.3, 9.0], stone, [0.5, 2.75, -10.9], 0.0, true);
    add([0.2, 2.6, 9.0], stone, [-0.7, 1.3, -10.9], 0.0, true);
    add([0.2, 2.6, 9.0], stone, [1.7, 1.3, -10.9], 0.0, true);
    add([2.6, 2.6, 0.2], stone, [0.5, 1.3, -15.5], 0.0, true);
    // Ceiling beams.
    for z in [-0.5, -3.5] {
        add([8.0, 0.32, 0.3], wood, [0.0, 3.34, z], 0.0, true);
    }
    // A door in the right wall, banded with iron.
    add([0.1, 2.2, 1.2], wood, [3.96, 1.1, -2.0], 0.0, true);
    for y in [0.45, 1.75] {
        add([0.03, 0.08, 1.0], metal, [3.9, y, -2.0], 0.0, true);
    }
    add([0.06, 0.06, 0.06], metal, [3.88, 1.1, -1.55], 0.0, false);
    // The wall torch on the left wall: an iron bracket, a wooden haft, a flame.
    add([0.3, 0.06, 0.06], metal, [-3.86, 1.95, -3.0], 0.0, true);
    add([0.04, 0.3, 0.04], metal, [-3.86, 2.08, -3.0], 0.0, true);
    add([0.06, 0.42, 0.06], wood, [-3.72, 2.12, -3.0], 0.0, false);
    add([0.1, 0.16, 0.1], flame, [-3.72, 2.42, -3.0], 0.0, false);
    // An iron grate in the floor.
    add([1.1, 0.04, 0.08], metal, [1.8, 0.02, -3.0], 0.0, true);
    add([1.1, 0.04, 0.08], metal, [1.8, 0.02, -4.0], 0.0, true);
    for i in 0..6 {
        let x = 1.3 + 0.2 * f64::from(i);
        add([0.05, 0.05, 1.0], metal, [x, 0.025, -3.5], 0.0, true);
    }
    // A chest with iron bands, and a stool.
    add([1.0, 0.6, 0.6], wood, [-2.6, 0.3, 0.6], 15.0, true);
    for dx in [-0.3, 0.3] {
        let off = DQuat::from_rotation_y(15f64.to_radians()) * DVec3::new(dx, 0.0, 0.0);
        add(
            [0.06, 0.62, 0.62],
            metal,
            [-2.6 + off.x, 0.3, 0.6 + off.z],
            15.0,
            true,
        );
    }
    add([0.5, 0.45, 0.5], wood, [2.4, 0.225, 0.4], -20.0, true);

    let extra = AssetSet::from_meshes(meshes, Vec::new());
    assets.models.extend(extra.models);

    let k = if set == Set::Retro { 1.0 } else { LOOK_LIGHT };
    let lights = vec![
        PointLight {
            key: EntityKey(1000),
            pos: DVec3::new(-3.62, 2.48, -3.0),
            color: TORCH.map(|c| c * k),
            radius: 12.0,
            shadows: true,
        },
        PointLight {
            key: EntityKey(1002),
            pos: DVec3::new(0.5, 2.2, -13.5),
            color: FAR.map(|c| c * k),
            radius: 6.0,
            shadows: false,
        },
    ];
    let snapshot = Snapshot {
        instances,
        lights,
        environment: Environment {
            ambient: [0.16, 0.16, 0.2],
            bands: 4,
            palette: Some(PaletteId(0)),
            fog: Some(Fog {
                color: [0.02, 0.02, 0.03],
                start: 4.0,
                end: 16.0,
                steps: 4,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let maps = match set {
        Set::Retro => Vec::new(),
        Set::Scanned => load_maps(&materials.join("scanned"))?,
        Set::Procedural => load_maps(&materials.join("procedural"))?,
    };
    Ok((assets, maps, snapshot))
}

/// `base` with the woman as `who` and her lantern's light, seen from `camera`.
pub fn place(base: &Snapshot, set: Set, camera: CameraState, who: Who) -> Snapshot {
    let mut snap = base.clone();
    snap.camera = camera;
    let skinned = Some(Skinned {
        body: WOMAN,
        anim: AnimState::new(Clip::new(IDLE, Tick(0))),
    });
    let lamp = Instance {
        key: LAMP,
        model: LANTERN,
        pos: EYE_LIGHT,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::default(),
        fade: 0,
        skinned: None,
    };
    let (feet, facing, light) = match who {
        Who::Standing(feet, facing) => {
            snap.attached.push(Attached {
                instance: Instance {
                    pos: IN_HAND,
                    rot: DQuat::from_xyzw(0.425_050, 0.336_437, -0.388_292, 0.745_234).normalize(),
                    ..lamp
                },
                parent: HER,
                bone: "hand_r".into(),
            });
            let light = feet + DQuat::from_rotation_y(facing) * BODY_LIGHT;
            (feet, facing, light)
        }
        Who::Eye => {
            snap.viewmodel.push(Instance {
                key: HER,
                model: ModelId(0),
                pos: ARMS,
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::ARMS | InstanceFlags::HOLD | InstanceFlags::STEADY,
                fade: 0,
                skinned,
            });
            snap.viewmodel.push(lamp);
            let feet = camera.pos - DVec3::new(0.0, 1.62, 0.0);
            (feet, camera.yaw, camera.pos + camera.rotation() * EYE_LIGHT)
        }
    };
    let mut flags = InstanceFlags::CASTS_SHADOW | InstanceFlags::HOLD;
    if matches!(who, Who::Eye) {
        flags = flags | InstanceFlags::SHADOW_ONLY | InstanceFlags::STEADY;
    }
    snap.instances.push(Instance {
        key: HER,
        model: ModelId(0),
        pos: feet,
        rot: DQuat::from_rotation_y(facing),
        scale: 1.0,
        flags,
        fade: 0,
        skinned,
    });
    // Half the torch's scale: the lantern sits a hand's width from her arm.
    let k = if set == Set::Retro {
        1.0
    } else {
        LOOK_LIGHT * 0.5
    };
    snap.lights.push(PointLight {
        key: EntityKey(1001),
        pos: light,
        color: LANTERN_LIGHT.map(|c| c * k),
        radius: 5.0,
        shadows: false,
    });
    snap.lights.sort_by_key(|l| l.key);
    snap
}

/// The render settings for `set`.
pub fn config(set: Set, profile: bool) -> RenderConfig {
    RenderConfig {
        width: WIDTH,
        height: HEIGHT,
        profile,
        look: (set != Set::Retro).then(Look::default),
        ..RenderConfig::default()
    }
}

/// Runs `oxel look`.
///
/// # Errors
///
/// Returns GPU, asset and I/O errors.
pub fn run(args: &LookArgs) -> anyhow::Result<()> {
    let gpu = Gpu::new(&args.adapter).context("open the GPU")?;
    let adapter = gpu.adapter.get_info().name;
    std::fs::create_dir_all(&args.out)?;
    let views = views();
    let mut report = format!("# oxel look on {adapter}, {WIDTH}x{HEIGHT}\n");
    let mut shots: Vec<Vec<Image>> = vec![Vec::new(); views.len()];
    for set in Set::ALL {
        let (assets, maps, base) = chamber(set, &args.demo, &args.materials)?;
        for (view, shots) in views.iter().zip(&mut shots) {
            // A fresh renderer per view, so nothing carries over between views.
            let mut renderer = Renderer::with_materials(&gpu, config(set, false), &assets, &maps)
                .context("create renderer")?;
            let snap = place(&base, set, view.camera, view.who);
            renderer.render(&gpu, &snap, &snap, 1.0);
            let image = renderer.capture(&gpu)?;
            image.write_png(&args.out.join(format!("{}-{}.png", view.name, set.name())))?;
            shots.push(image);
        }
        if args.crawl {
            for (name, frames, speed) in TURNS {
                let (count, rebases, crawling) =
                    turn(&gpu, set, &assets, &maps, &base, frames, speed)?;
                writeln!(
                    report,
                    "crawl {} {name}: crawl {:.3}% shimmer {:.3}% ({} of {} pixels), rebases {rebases}, crawling frames without a rebase {crawling}",
                    set.name(),
                    count.crawl_pct(),
                    count.shimmer_pct(),
                    count.crawl,
                    count.considered,
                )?;
            }
        }
        if args.times {
            let ms = times(&gpu, set, &assets, &maps, &base, &views)?;
            writeln!(report, "gpu {} {}", set.name(), ms)?;
        }
    }
    for (view, images) in views.iter().zip(&shots) {
        let colours: Vec<String> = images
            .iter()
            .zip(Set::ALL)
            .map(|(i, s)| format!("{} {}", s.name(), distinct_colours(i)))
            .collect();
        writeln!(report, "colours {}: {}", view.name, colours.join(", "))?;
        let sheet = row(&images.iter().map(|i| i.upscale(2)).collect::<Vec<_>>());
        sheet.write_png(&args.out.join(format!("{}-sheet.png", view.name)))?;
        if let Some(dir) = &args.sheets {
            sheet.write_png(&dir.join(format!("{}.png", view.name)))?;
        }
    }
    if let Some(dir) = &args.reference {
        reference(dir, &shots, &args.out.join("reference.png"))?;
    }
    std::fs::write(args.out.join("report.txt"), &report)?;
    print!("{report}");
    Ok(())
}

/// Renders a turn and sums its crawl (SPEC 8.4) on the canvas before fog:
/// the count, the re-anchors, and the frames that crawled without one.
fn turn(
    gpu: &Gpu,
    set: Set,
    assets: &AssetSet,
    maps: &[MaterialMaps],
    base: &Snapshot,
    frames: u32,
    speed: f64,
) -> anyhow::Result<(CrawlCount, u32, u32)> {
    let mut renderer = Renderer::with_materials(gpu, config(set, false), assets, maps)?;
    let mut prev: Option<CrawlFrame> = None;
    let mut total = CrawlCount::default();
    let (mut rebases, mut crawling) = (0, 0);
    for i in 0..frames {
        let snap = place(base, set, turn_camera(i, speed), SHE);
        let info = renderer.render(gpu, &snap, &snap, 1.0);
        let color = renderer.capture_prefog(gpu)?;
        let (dist, mask) = renderer.capture_debug(gpu)?;
        let frame = CrawlFrame {
            projection: info.projection,
            color,
            dist,
            mask,
            display: None,
        };
        if let Some(p) = &prev {
            let c = crawl(p, &frame);
            total.add(c);
            if info.rebased {
                rebases += 1;
            } else if c.crawl > 0 {
                crawling += 1;
            }
        }
        prev = Some(frame);
    }
    Ok((total, rebases, crawling))
}

/// Median GPU milliseconds per frame (shadows, world, composite) over 30
/// frames of each view after a warm-up frame.
fn times(
    gpu: &Gpu,
    set: Set,
    assets: &AssetSet,
    maps: &[MaterialMaps],
    base: &Snapshot,
    views: &[View],
) -> anyhow::Result<String> {
    let mut all = Vec::new();
    let mut parts = [Vec::new(), Vec::new(), Vec::new()];
    for view in views {
        let mut renderer = Renderer::with_materials(gpu, config(set, true), assets, maps)?;
        let snap = place(base, set, view.camera, view.who);
        renderer.render(gpu, &snap, &snap, 1.0);
        for _ in 0..30 {
            let info = renderer.render(gpu, &snap, &snap, 1.0);
            // Waits for the frame, so the timer's queries resolve.
            renderer.capture(gpu)?;
            let Some(t) = info.gpu else {
                return Ok("no timestamp queries on this adapter".into());
            };
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            parts[0].push(ms(t.shadows));
            parts[1].push(ms(t.world));
            parts[2].push(ms(t.composite));
            all.push(ms(t.shadows) + ms(t.world) + ms(t.composite));
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    Ok(format!(
        "median {:.2} ms (shadows {:.2}, world {:.2}, composite {:.2}), worst {:.2} ms",
        median(&mut all),
        median(&mut parts[0]),
        median(&mut parts[1]),
        median(&mut parts[2]),
        all.last().copied().unwrap_or(0.0)
    ))
}

/// The number of distinct RGB colours in `image`.
pub fn distinct_colours(image: &Image) -> usize {
    let mut c: Vec<[u8; 3]> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    c.sort_unstable();
    c.dedup();
    c.len()
}

/// Lays `images` (all one size) side by side with 8-pixel white gaps.
fn row(images: &[Image]) -> Image {
    let (w, h) = (images[0].width, images[0].height);
    let n = u32::try_from(images.len()).expect("few images");
    let gap = 8;
    let mut sheet = Image::new(n * w + (n - 1) * gap, h, [255; 4]);
    for (i, img) in (0..n).zip(images) {
        for y in 0..h {
            for x in 0..w {
                sheet.set(i * (w + gap) + x, y, img.get(x, y));
            }
        }
    }
    sheet
}

/// Each reference image beside the scanned and procedural wide and
/// third-person views, all scaled to 768 pixels wide (local only: the
/// references are someone else's work).
fn reference(dir: &Path, shots: &[Vec<Image>], out: &Path) -> anyhow::Result<()> {
    let mut refs: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    refs.sort();
    let mut rows = Vec::new();
    for path in refs {
        let r = Image::read_png_any(&path).with_context(|| format!("read {}", path.display()))?;
        let mut tiles = vec![fit(&r, 768, 432)];
        for v in [0, 2] {
            for s in [0, 1] {
                tiles.push(shots[v][s].upscale(2));
            }
        }
        rows.push(row(&tiles));
    }
    if rows.is_empty() {
        bail!("no PNG references in {}", dir.display());
    }
    let w = rows[0].width;
    let h: u32 = rows.iter().map(|r| r.height + 8).sum();
    let mut sheet = Image::new(w, h, [255; 4]);
    let mut oy = 0;
    for r in &rows {
        for y in 0..r.height {
            for x in 0..r.width {
                sheet.set(x, oy + y, r.get(x, y));
            }
        }
        oy += r.height + 8;
    }
    sheet.write_png(out)?;
    println!("reference sheet: {}", out.display());
    Ok(())
}

/// `image` scaled by nearest sampling to fit `w` by `h`, centred on black.
fn fit(image: &Image, w: u32, h: u32) -> Image {
    let s = f64::min(
        f64::from(w) / f64::from(image.width),
        f64::from(h) / f64::from(image.height),
    );
    let mut out = Image::new(w, h, [0, 0, 0, 255]);
    let (sw, sh) = (f64::from(image.width) * s, f64::from(image.height) * s);
    let (ox, oy) = ((f64::from(w) - sw) / 2.0, (f64::from(h) - sh) / 2.0);
    for y in 0..h {
        for x in 0..w {
            let fx = (f64::from(x) + 0.5 - ox) / s;
            let fy = (f64::from(y) + 0.5 - oy) / s;
            if fx >= 0.0 && fy >= 0.0 && fx < f64::from(image.width) && fy < f64::from(image.height)
            {
                // Inside the image, so the floors are in range.
                out.set(x, y, image.get(fx as u32, fy as u32));
            }
        }
    }
    out
}

/// Loads a set's committed maps: `<surface>.base.png` (sRGB albedo, AO in
/// alpha) and `<surface>.surface.png` (normal x and y, roughness, metallic).
///
/// # Errors
///
/// Returns I/O errors and maps of the wrong size.
pub fn load_maps(dir: &Path) -> anyhow::Result<Vec<MaterialMaps>> {
    let mut out = Vec::new();
    for name in SURFACES {
        let read = |kind: &str| -> anyhow::Result<Image> {
            let path = dir.join(format!("{name}.{kind}.png"));
            let image =
                Image::read_png(&path).with_context(|| format!("read {}", path.display()))?;
            if image.width != MATERIAL_SIZE || image.height != MATERIAL_SIZE {
                bail!(
                    "{}: {}x{}, want {MATERIAL_SIZE}x{MATERIAL_SIZE}",
                    path.display(),
                    image.width,
                    image.height
                );
            }
            Ok(image)
        };
        let base = read("base")?;
        let surface = read("surface")?;
        let mut m = MaterialMaps::filled(name, [0; 3], 0, 0);
        for (i, (b, s)) in base
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(surface.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            m.albedo[i] = [b[0], b[1], b[2]];
            m.ao[i] = b[3];
            let x = f64::from(s[0]) / 127.5 - 1.0;
            let y = f64::from(s[1]) / 127.5 - 1.0;
            let z = (1.0 - x * x - y * y).max(0.0).sqrt();
            // In 0..=255 by construction.
            m.normal[i] = [s[0], s[1], ((z * 0.5 + 0.5) * 255.0).round() as u8];
            m.roughness[i] = s[2];
            m.metallic[i] = s[3];
        }
        m.validate()?;
        out.push(m);
    }
    Ok(out)
}

/// Writes a material's maps in the committed layout [`load_maps`] reads.
fn write_maps(dir: &Path, m: &MaterialMaps) -> anyhow::Result<()> {
    let n = usize::try_from(m.size * m.size).context("size")?;
    let mut base = Image::new(m.size, m.size, [0; 4]);
    let mut surface = Image::new(m.size, m.size, [0; 4]);
    for i in 0..n {
        let a = m.albedo[i];
        base.rgba[i * 4..i * 4 + 4].copy_from_slice(&[a[0], a[1], a[2], m.ao[i]]);
        let nn = m.normal[i];
        surface.rgba[i * 4..i * 4 + 4].copy_from_slice(&[
            nn[0],
            nn[1],
            m.roughness[i],
            m.metallic[i],
        ]);
    }
    base.write_png(&dir.join(format!("{}.base.png", m.name)))?;
    surface.write_png(&dir.join(format!("{}.surface.png", m.name)))?;
    Ok(())
}

/// Runs `oxel look-maps`: each chosen scanned material, box-filtered to
/// [`MATERIAL_SIZE`] texels (albedo in linear light, normals renormalized).
///
/// # Errors
///
/// Returns I/O errors and sources whose size isn't a whole multiple.
pub fn run_maps(args: &MapsArgs) -> anyhow::Result<()> {
    std::fs::create_dir_all(&args.out)?;
    for (name, source) in SCANNED {
        let dir = args.src.join(source);
        let read = |file: &str| -> anyhow::Result<Option<Image>> {
            let path = dir.join(file);
            if !path.exists() {
                return Ok(None);
            }
            Image::read_png_any(&path)
                .map(Some)
                .with_context(|| format!("read {}", path.display()))
        };
        let diffuse = read("diffuse.png")?.context("no diffuse map")?;
        let normal = read("normal.png")?.context("no normal map")?;
        let arm = read("arm.png")?;
        let rough = read("rough.png")?;
        let ao = read("ao.png")?;
        let metal = read("metal.png")?;
        let size = MATERIAL_SIZE;
        let linear: Vec<f64> = (0..=255u8)
            .map(|c| {
                let c = f64::from(c) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    libm::pow((c + 0.055) / 1.055, 2.4)
                }
            })
            .collect();
        let albedo = downsample(&diffuse, size, |p| {
            [
                linear[usize::from(p[0])],
                linear[usize::from(p[1])],
                linear[usize::from(p[2])],
            ]
        })?;
        let normals = downsample(&normal, size, |p| {
            [
                f64::from(p[0]) / 127.5 - 1.0,
                f64::from(p[1]) / 127.5 - 1.0,
                f64::from(p[2]) / 127.5 - 1.0,
            ]
        })?;
        // AO, roughness, metallic: from the packed map when there is one.
        let channel = |img: &Option<Image>, c: usize, fallback: f64| -> anyhow::Result<Vec<f64>> {
            match img {
                Some(i) => Ok(downsample(i, size, |p| [f64::from(p[c]) / 255.0; 3])?
                    .into_iter()
                    .map(|v| v[0])
                    .collect()),
                None => Ok(vec![fallback; usize::try_from(size * size)?]),
            }
        };
        let (ao, rough, metal) = match &arm {
            Some(_) => (
                channel(&arm, 0, 1.0)?,
                channel(&arm, 1, 0.8)?,
                channel(&arm, 2, 0.0)?,
            ),
            None => (
                channel(&ao, 0, 1.0)?,
                channel(&rough, 0, 0.8)?,
                channel(&metal, 0, 0.0)?,
            ),
        };
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut m = MaterialMaps::filled(name, [0; 3], 0, 0);
        for i in 0..albedo.len() {
            m.albedo[i] = albedo[i].map(oxel_asset::pbr::linear_to_srgb);
            let n = normals[i];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
            m.normal[i] = n.map(|c| byte((c / len) * 0.5 + 0.5));
            m.ao[i] = byte(ao[i]);
            m.roughness[i] = byte(rough[i]);
            m.metallic[i] = byte(metal[i]);
        }
        write_maps(&args.out, &m)?;
        println!("{name}: {source}");
    }
    Ok(())
}

/// Box-filters `image` down to `size` square, averaging `f` of each pixel.
fn downsample(
    image: &Image,
    size: u32,
    f: impl Fn([u8; 4]) -> [f64; 3],
) -> anyhow::Result<Vec<[f64; 3]>> {
    if image.width != image.height || !image.width.is_multiple_of(size) {
        bail!(
            "{}x{} isn't a square multiple of {size}",
            image.width,
            image.height
        );
    }
    let k = image.width / size;
    let w = f64::from(k * k);
    let mut out = Vec::with_capacity(usize::try_from(size * size)?);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0; 3];
            for dy in 0..k {
                for dx in 0..k {
                    let v = f(image.get(x * k + dx, y * k + dy));
                    for c in 0..3 {
                        sum[c] += v[c];
                    }
                }
            }
            out.push(sum.map(|s| s / w));
        }
    }
    Ok(out)
}
