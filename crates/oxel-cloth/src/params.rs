//! Live parameters for cloth, strands, cords and their world, declared through
//! [`oxel_systems::params!`] so a menu or configuration can inspect and adjust them while
//! the simulation runs. All values are in SI units.
use oxel_systems::{params, params::unit};

params! {
    /// Player-facing cloth parameters shown in the debug menu.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Tuning {
        /// How cloth meets the air, folds and tears.
        pub fabric: Physics = Physics::default(), "fabric";
        /// Ropes and pegs left behind when a tie-down tears.
        pub cords: CordSpec = CordSpec::default(), "cords";
        /// Coulomb friction of cloth sliding on the ground.
        pub ground_grip: f32 = 0.4, "grip on the ground" [0.0..=10., "", 0.05];
        /// Whether cloth layers collide with each other.
        pub self_collide: bool = true, "meets itself";
        /// Wetting, drying, wicking, buoyancy and water drag.
        pub wet: WetParams = WetParams::default(), "wet";
        /// Fabric tear strength, notch concentration and ripped edge fringe.
        pub tear: TearParams = TearParams::default(), "tear";
    }
}

params! {
    /// All cloth, strand, cord and world parameters grouped under one root.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct ClothParams {
        /// Aerodynamics, material nonlinearities, tearing and surface rendering.
        pub physics: Physics = Physics::default(), "physics";
        /// Substepping, thread solver, contacts, self-collision and sleeping.
        pub solver: Solver = Solver::default(), "solver";
        /// World queries, wind cadence, ground friction and floating origin.
        pub world: WorldParams = WorldParams::default(), "world";
        /// Torn cord rope links and tent pegs.
        pub cord: CordSpec = CordSpec::default(), "cord";
        /// Articulated rigs and dangling strands.
        pub strand: StrandParams = StrandParams::default(), "strand";
        /// Wetting, drying, wicking, buoyancy and water drag.
        pub wet: WetParams = WetParams::default(), "wet";
        /// Fabric tear strength, notch concentration and ripped edge fringe.
        pub tear: TearParams = TearParams::default(), "tear";
    }
}

params! {
    /// Wet cloth absorption, evaporation, capillary wicking, softening and underwater drag.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct WetParams {
        /// Water density for Archimedes buoyancy and underwater drag, kg/m³.
        pub water_density: f32 = 1000., "water density" [100.0..=2000., "kg/m³", 10.];
        /// Rate at which submerged cloth saturates toward full water hold, 1/s.
        pub soak_rate: f32 = 1.4, "soak rate" [0.0..=20., "1/s", 0.1];
        /// Base evaporation rate in 1 m/s dry warm air, 1/s.
        pub dry_rate: f32 = 0.008, "dry rate" [0.0..=1., "1/s", 0.001];
        /// Capillary wicking diffusivity along yarns, m²/s.
        pub wick_diffusivity: f32 = 3e-4, "wicking" [0.0..=1e-2, "m²/s", 1e-4];
        /// Maximum bending stiffness drop when saturated, scaled by hydrophilicity.
        pub bend_soften: f32 = 0.45, "wet softening" [0.0..=0.9, unit::PERCENT, 0.05];
        /// Extra viscous damping when saturated, 1/s.
        pub wet_damping: f32 = 3.0, "wet damping" [0.0..=20., "1/s", 0.25];
        /// Laplace capillary adhesion pressure on contacting surfaces, Pa.
        pub cling_pa: f32 = 18.0, "wet cling" [0.0..=200., "Pa", 1.];
        /// Normal drag coefficient when submerged in water.
        pub water_drag: f32 = 1.4, "water drag" [0.0..=5., "", 0.1];
        /// Tangential skin-friction coefficient when submerged in water.
        pub water_skin_drag: f32 = 0.03, "water skin drag" [0.0..=1., "", 0.005];
        /// Added-water boundary-layer thickness for underwater inertia, m.
        pub water_added_thick: f32 = 0.04, "added water depth" [0.0..=0.5, unit::CENTIMETRE, 0.005];
        /// Evaporation fraction remaining in still air versus 1 m/s wind.
        pub still_air_dry: f32 = 0.35, "still air drying" [0.0..=1., unit::PERCENT, 0.05];
        /// Ambient specific humidity used by standalone wet cloth, kg/kg.
        pub ambient_humidity: f32 = 0.006, "air humidity" [0.0..=0.05, "kg/kg", 0.001];
        /// Ambient air temperature used by standalone wet cloth, K.
        pub ambient_temp_k: f32 = 288.15, "air temperature" [220.0..=340., "K", 1.];
        /// Extra evaporation multiplier under 1000 W/m² direct sunlight.
        pub sun_dry_boost: f32 = 1.8, "sun drying boost" [0.0..=10., "", 0.1];
        /// Reference clear-sky direct solar irradiance for drying normalization, W/m².
        pub sun_ref_wm2: f32 = 1000., "sun reference" [100.0..=2000., "W/m²", 50.];
        /// Maximum normalized solar irradiance cap for drying rate.
        pub sun_max_norm: f32 = 1.5, "sun max factor" [0.5..=5., "", 0.1];
        /// Vertical transition band width across a water surface for partial submersion, m.
        pub submerge_band: f64 = 0.02, "submerge band" [1e-3..=0.2, "m"];
    }
}

params! {
    /// Default outdoor person jacket hem, hood and strap geometry matching `PERSON` in `oxel-walker`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct OutfitSpec {
        /// Waist-ring height above boot soles, m.
        pub hem_top_y: f64 = 1.05, "hem waist height" [0.5..=2., "m"];
        /// Jacket hem drop below waist ring, m.
        pub hem_height: f64 = 0.21, "hem drop" [0.05..=0.8, "m"];
        /// Waist ellipse semi-axis along X (side-to-side), m.
        pub hem_top_rx: f64 = 0.185, "waist half-width" [0.05..=0.5, "m"];
        /// Waist ellipse semi-axis along Z (front-to-back), m.
        pub hem_top_rz: f64 = 0.145, "waist half-depth" [0.05..=0.5, "m"];
        /// Bottom hem flare semi-axis along X, m.
        pub hem_bot_rx: f64 = 0.220, "hem half-width" [0.05..=0.6, "m"];
        /// Bottom hem flare semi-axis along Z, m.
        pub hem_bot_rz: f64 = 0.175, "hem half-depth" [0.05..=0.6, "m"];
        /// Waist center Z offset in person rest frame, m.
        pub hem_center_z: f64 = -0.010, "waist center z" [-0.2..=0.2, "m"];
        /// Hood collar attachment height above boot soles, m.
        pub hood_collar_y: f64 = 1.50, "hood collar height" [0.8..=2.2, "m"];
        /// Hood collar Z offset behind chest center, m.
        pub hood_collar_z: f64 = -0.145, "hood collar z" [-0.4..=0.2, "m"];
        /// Hood flat width across crown, m.
        pub hood_width: f64 = 0.34, "hood width" [0.1..=0.8, "m"];
        /// Hood resting drape depth down back, m.
        pub hood_depth: f64 = 0.25, "hood depth" [0.08..=0.6, "m"];
        /// Hood vertical drape ratio when resting behind shoulders.
        pub hood_drape_y: f64 = 0.65, "hood drape y" [0.0..=1., ""];
        /// Hood backward drape ratio when resting behind shoulders.
        pub hood_drape_z: f64 = 0.75, "hood drape z" [0.0..=1., ""];
        /// Dangling backpack strap length, m.
        pub strap_len: f32 = 0.28, "pack strap length" [0.05..=1., "m"];
        /// Boot lace loop perimeter length, m.
        pub lace_len: f32 = 0.24, "boot lace length" [0.05..=1., "m"];
        /// Body capsule surface friction against clothing.
        pub body_grip: f32 = 0.3, "body cloth grip" [0.0..=2., ""];
        /// Maximum substep for player dynamic garments, s.
        pub player_max_step: f32 = 1. / 240., "player cloth step" [1e-4..=1. / 60., "s"];
        /// Maximum substep for nearby non-player garments, s.
        pub nearby_max_step: f32 = 1. / 120., "nearby cloth step" [1e-4..=1. / 30., "s"];
        /// Pelvis capsule radius, m.
        pub pelvis_radius: f32 = 0.125, "pelvis radius" [0.05..=0.3, "m"];
        /// Torso/chest capsule radius, m.
        pub chest_radius: f32 = 0.135, "chest radius" [0.05..=0.35, "m"];
        /// Head/neck capsule radius, m.
        pub head_radius: f32 = 0.090, "head radius" [0.04..=0.2, "m"];
        /// Upper thigh capsule radius, m.
        pub thigh_radius: f32 = 0.078, "thigh radius" [0.03..=0.2, "m"];
        /// Lower shin capsule radius, m.
        pub shin_radius: f32 = 0.058, "shin radius" [0.02..=0.15, "m"];
        /// Boot/foot capsule radius, m.
        pub foot_radius: f32 = 0.052, "boot radius" [0.02..=0.15, "m"];
        /// Shoulder strap lateral X offset on chest, m.
        pub strap_x: f64 = 0.11, "strap offset x" [0.02..=0.3, "m"];
        /// Shoulder strap vertical height above soles, m.
        pub strap_y: f64 = 1.24, "strap height" [0.5..=2., "m"];
        /// Shoulder strap forward Z offset on chest, m.
        pub strap_z: f64 = 0.12, "strap offset z" [-0.3..=0.3, "m"];
        /// Boot lace attachment height above soles, m.
        pub lace_y: f64 = 0.11, "lace height" [0.02..=0.4, "m"];
        /// Boot lace forward Z offset, m.
        pub lace_z: f64 = 0.04, "lace offset z" [-0.2..=0.3, "m"];
        /// Boot lateral X offset from center, m.
        pub foot_x: f64 = 0.118, "foot offset x" [0.04..=0.3, "m"];
        /// Rest-pose pelvis height above boot soles, m.
        pub pelvis_y: f64 = 0.99, "pelvis height" [0.4..=1.8, "m"];
        /// Rest-pose spine height above boot soles, m.
        pub spine_y: f64 = 1.06, "spine height" [0.4..=1.9, "m"];
        /// Rest-pose chest height above boot soles, m.
        pub chest_y: f64 = 1.19, "chest height" [0.5..=2.0, "m"];
        /// Rest-pose neck height above boot soles, m.
        pub neck_y: f64 = 1.53, "neck height" [0.7..=2.2, "m"];
        /// Rest-pose head height above boot soles, m.
        pub head_y: f64 = 1.63, "head height" [0.8..=2.4, "m"];
        /// Rest-pose knee/shin height above boot soles, m.
        pub shin_y: f64 = 0.55, "shin height" [0.2..=1.2, "m"];
        /// Rest-pose foot/ankle height above boot soles, m.
        pub foot_y: f64 = 0.10, "foot height" [0.02..=0.4, "m"];
        /// Pelvis/chest capsule end extension margin, m.
        pub torso_cap_pad: f64 = 0.05, "torso capsule pad" [0.0..=0.2, "m"];
        /// Head/foot capsule end extension margin, m.
        pub limb_cap_pad: f64 = 0.10, "limb capsule pad" [0.0..=0.3, "m"];
    }
}

params! {
    /// Psychrometric and saturation constants for wet-cloth evaporation (Alduchov & Eskridge 1996).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) struct WetAtmosphere {
        /// Freezing point of water, K.
        pub zero_c: f32 = 273.15, "zero celsius" [270.0..=280., "K"];
        /// Reference temperature above freezing for base evaporation rate, °C.
        pub ref_c: f32 = 15.0, "reference temp" [1.0..=50., "°C"];
        /// Temperature clamp range around freezing, °C.
        pub max_temp_c: f32 = 80.0, "temp clamp" [10.0..=120., "°C"];
        /// Saturation vapour pressure at 0 °C, Pa.
        pub sat_pa: f32 = 610.94, "sat pressure" [100.0..=2000., "Pa"];
        /// Magnus-Tetens exponent numerator.
        pub magnus_a: f32 = 17.625, "magnus a" [1.0..=40., ""];
        /// Magnus-Tetens temperature offset, °C.
        pub magnus_b: f32 = 243.04, "magnus b" [100.0..=400., "°C"];
        /// Ratio of water-vapour to dry-air molar masses.
        pub vapor_ratio: f32 = 0.622, "vapor ratio" [0.1..=1., ""];
        /// Standard sea-level atmospheric pressure, Pa.
        pub std_pressure: f32 = 101_325.0, "sea level pressure" [5e4..=2e5, "Pa"];
        /// Minimum evaporation temperature multiplier in cold air.
        pub min_temp_factor: f32 = 0.15, "cold dry floor" [0.01..=1., ""];
        /// Maximum evaporation temperature multiplier in hot air.
        pub max_temp_factor: f32 = 3.0, "hot dry cap" [1.0..=10., ""];
        /// Residual dry-driving fraction at 100% relative humidity.
        pub min_rh_gap: f32 = 0.05, "humid dry floor" [0.0..=0.5, ""];
    }
}

params! {
    /// Material absorption, fiber density and garment pattern defaults.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) struct FabricWetPresets {
        /// Default woven water hold, kg/kg.
        pub woven_hold: f64 = 1.5, "woven water hold" [0.0..=5., ""];
        /// Cellulose fiber solid density, kg/m³.
        pub woven_density: f64 = 1520., "cellulose density" [500.0..=3000., "kg/m³"];
        /// Rubber elastomer solid density, kg/m³.
        pub rubber_density: f64 = 1100., "rubber density" [500.0..=3000., "kg/m³"];
        /// Cotton plain-weave water hold, kg/kg.
        pub cotton_hold: f64 = 2.2, "cotton water hold" [0.0..=5., ""];
        /// Heavy cotton canvas water hold, kg/kg.
        pub canvas_hold: f64 = 1.4, "canvas water hold" [0.0..=5., ""];
        /// Ripstop nylon water hold, kg/kg.
        pub nylon_hold: f64 = 0.15, "nylon water hold" [0.0..=5., ""];
        /// Polyamide (nylon) fiber solid density, kg/m³.
        pub nylon_density: f64 = 1140., "nylon density" [500.0..=3000., "kg/m³"];
        /// Hood collar-to-crown width ratio.
        pub hood_collar: f64 = 0.78, "hood collar ratio" [0.2..=1., ""];
        /// Hood front corner depth rounding fraction.
        pub hood_corner: f64 = 0.12, "hood corner taper" [0.0..=0.5, ""];
    }
}

params! {
    /// Fabric tearing thresholds, notch stress concentration and ripped-edge geometry.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct TearParams {
        /// Whether fabric links can tear under excessive tension.
        pub enabled: bool = true, "fabric tears";
        /// Global multiplier on fabric tear strength.
        pub strength_scale: f32 = 1.0, "tear strength" [0.05..=10., "", 0.05];
        /// Stress concentration beside an existing torn link, ASTM D2261 tongue-vs-grab.
        pub notch_factor: f32 = 2.8, "notch concentration" [1.0..=8., "", 0.2];
        /// Whether a torn eyelet seeds a notch in the surrounding hem.
        pub eyelet_notch: bool = true, "eyelet notches hem";
        /// Jagged sub-cell tooth amplitude on ripped edges, in multiples of cell size.
        pub jaggedness: f32 = 0.16, "tear fringe" [0.0..=0.25, "", 0.02];
    }
}

params! {
    /// How cloth meets air, gives way when pushed, tears and is drawn.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Physics {
        /// Air density for standalone cloths without a world field, kg/m³.
        pub air_density: f32 = 1.2, "air density" [0.0..=10., "kg/m³", 0.1];
        /// Drag coefficient of a flat piece square to the wind, Hoerner 1965.
        pub plate_drag: f32 = 1.17, "drag of a flat piece" [0.0..=5., "", 0.05];
        /// Turbulent skin friction of both cloth faces together, Hoerner 1965.
        pub skin_friction: f32 = 0.0125, "friction of the air" [0.0..=1., "", 0.005];
        /// Sine of the angle of attack where thin-plate stall begins (~10 deg, Hoerner 1965).
        pub stall_start: f32 = 0.17, "stall begins" [0.01..=0.5, "", 0.01];
        /// Sine of the angle of attack where thin-plate lift finishes falling off (~25 deg, Hoerner 1965).
        pub stall_end: f32 = 0.42, "stall ends" [0.2..=1., "", 0.01];
        /// Share of carried-air momentum lost past a stalled trailing edge.
        pub wake_loss: f32 = 1. / 3., "wake loss" [0.0..=1., "", 0.05];
        /// Least fraction of cloth area counted as exposed to the same airflow.
        pub min_open: f32 = 0.05, "least open area" [1e-3..=1., unit::PERCENT, 0.01];
        /// Compressive strain at which a cell-length thread segment has buckled.
        pub buckle_strain: f32 = 0.05, "buckles at" [1e-3..=0.5, unit::PERCENT, 0.005];
        /// Cubic stiffening factor for compressed links past buckling.
        pub crush_cubic: f32 = 3., "folds stiffen" [0.0..=100., ""];
        /// Stiffness of a pinned eyelet before compliance of the body, N/m.
        pub eyelet_firm: f32 = 2e5, "eyelets hold" [1.0..=1e7, "N/m"];
        /// Averaging window over which load must persist to tear an eyelet, s.
        pub tear_window: f32 = 0.02, "tears after" [0.0..=1., "s", 0.01];
        /// Fraction of the vertex mass carried away by a torn eyelet scrap.
        pub scrap_share: f32 = 0.25, "torn scrap share" [0.01..=1., unit::PERCENT, 0.01];
        /// Maximum bicubic bulge beyond flat triangles, in multiples of cell size.
        pub mesh_bulge: f32 = 0.15, "surface bulge" [0.0..=1., "", 0.01];
    }
}

impl Physics {
    /// Ordered stall interval `[start, end]` with a positive ramp width.
    pub fn stall(&self) -> [f32; 2] {
        let low = self.stall_start.clamp(0.01, 1.);
        let high = self.stall_end.max(low + 0.01);
        [low, high]
    }
}

params! {
    /// How the cloth solver advances through time.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Solver {
        /// Default longest substep, s.
        pub max_step: f32 = 1. / 240., "max step" [1e-4..=1. / 60., "s"];
        /// Shortest substep allowed under adaptive splitting, s.
        pub min_step: f32 = 1.5 / 960., "min step" [1e-5..=1. / 60., "s"];
        /// Maximum adaptive substep multiplier for sudden loads.
        pub max_substeps: usize = 16, "max substeps" [1.0..=64., "", 1.];
        /// Maximum step-size ratio for scaling warm-start displacements instead of resetting.
        pub max_step_jump: f32 = 4., "max step jump" [1.0..=10., ""];
        /// Period between broad-phase body contact searches, s.
        pub meet_period: f32 = 1. / 120., "meet period" [0.0..=0.1, "s"];
        /// Excess link strain that doubles the adaptive substep count.
        pub split_strain: f32 = 0.003, "split strain" [1e-5..=0.1, ""];
        /// Excess link strain below which calm time accumulates to step back down.
        pub calm_strain: f32 = 0.0015, "calm strain" [0.0..=0.1, ""];
        /// Calm duration required before halving the adaptive substep count, s.
        pub calm_hold: f32 = 0.5, "calm hold" [0.0..=60., "s"];
        /// Maximum exponential hold backoff multiplier when stepping down immediately re-triggers.
        pub split_hold_max: f32 = 8., "split hold backoff" [1.0..=32., "", 1.];
        /// Maximum Newton iterations per thread solve.
        pub thread_turns: usize = 8, "thread turns" [1.0..=64., "", 1.];
        /// Relative link error below which a thread solve stops early.
        pub thread_tol: f32 = 2e-3, "thread tolerance" [1e-6..=0.1, ""];
        /// Maximum link stiffness relative to endpoint inertia divided by step squared.
        pub stiff_cap: f32 = 2e4, "stiffness cap" [1.0..=1e5, ""];
        /// Warm-start retention factor for cell shear and twist forces.
        pub shear_kept: f32 = 0.6, "shear memory" [0.0..=0.75, ""];
        /// Slip length below which tie friction ramps linearly from stick, m.
        pub tie_sticks: f32 = 1e-5, "tie stick distance" [1e-7..=1e-2, "m"];
        /// Tangent relaxation factor for sliding tie friction in Newton steps.
        pub tie_slides: f32 = 0.7, "tie slide factor" [0.0..=0.95, ""];
        /// Exponential decay of force-change memory for warm-start trust.
        pub trust_decay: f32 = 0.8, "trust decay" [0.0..=0.99, ""];
        /// Sensitivity of warm-start trust drop to force changes.
        pub trust_gain: f32 = 1.5, "trust gain" [0.0..=100., ""];
        /// Gauss-Seidel sweeps over all body and self contacts per substep.
        pub contact_rounds: usize = 2, "contact rounds" [1.0..=16., "", 1.];
        /// Proximity margin for converting body contacts to leaning ties, in cell widths.
        pub body_near: f32 = 0.2, "body near" [0.0..=2., ""];
        /// Fraction of body penetration recovered in one substep.
        pub body_ease: f32 = 0.2, "body ease" [0.0..=1., ""];
        /// Displacement threshold below which a load uses contacts instead of a lean tie.
        pub body_light: f32 = 0.2, "body light" [0.0..=10., ""];
        /// Warm-start retention factor for body contact loads.
        pub body_kept: f32 = 0.5, "body memory" [0.0..=0.95, ""];
        /// Virtual cord length representing a solid surface for leaning ties, m.
        pub lean_far: f32 = 1., "lean cord" [0.1..=100., "m"];
        /// Maximum depenetration speed from deep body overlap, m/s.
        pub max_push_speed: f32 = 1., "max push speed" [0.0..=100., "m/s"];
        /// Whether cloth layers collide with each other.
        pub self_collide: bool = true, "self collide";
        /// Minimum cloth thickness fraction kept between contacting layers.
        pub self_floor: f32 = 0.1, "self floor" [1e-3..=0.5, ""];
        /// Fraction of self-contact overlap recovered in one substep.
        pub self_ease: f32 = 0.2, "self ease" [0.0..=1., ""];
        /// Warm-start retention factor for self-contact loads.
        pub self_kept: f32 = 0.8, "self memory" [0.0..=0.95, ""];
        /// Maximum continuous collision gate passes per substep.
        pub gate_rounds: usize = 12, "gate rounds" [1.0..=64., "", 1.];
        /// Maximum search iterations for stopped pairs in the collision gate.
        pub stop_turns: usize = 16, "stop turns" [1.0..=64., "", 1.];
        /// Broad-phase self-collision lookahead in substeps of current speed.
        pub broad_ahead: f32 = 8., "broad ahead" [1.0..=64., ""];
        /// Extra broad-phase self-collision margin, in cell widths.
        pub broad_slack: f32 = 0.1, "broad slack" [0.0..=2., ""];
        /// Maximum fraction of gap closed per side for stopped self-contact pairs.
        pub stop_approach: f32 = 0.45, "stop approach" [0.0..=0.49, ""];
        /// Relative speed below which contact-settling damping acts, m/s.
        pub calm_speed: f32 = 0.1, "calm speed" [1e-4..=10., "m/s"];
        /// Decay time constant for contact-settling damping, s.
        pub calm_time: f32 = 0.1, "calm time" [1e-3..=60., "s"];
        /// Interval between sleep motion checks, s.
        pub sleep_period: f32 = 0.5, "sleep period" [1. / 60. ..= 60., "s"];
        /// Consecutive still checks required before putting cloth to sleep.
        pub sleep_looks: usize = 2, "sleep looks" [1.0..=100., "", 1.];
    }
}

impl Solver {
    /// Ordered `(min_step, max_step)` with `min_step <= max_step`.
    pub fn step_bounds(&self) -> (f32, f32) {
        let high = self.max_step.max(1e-5);
        let low = self.min_step.clamp(1e-5, high);
        (low, high)
    }
    /// Ordered `(calm_strain, split_strain)` with `calm_strain <= split_strain`.
    pub fn strain_bounds(&self) -> (f32, f32) {
        let high = self.split_strain.max(1e-5);
        let low = self.calm_strain.clamp(0., high);
        (low, high)
    }
}

params! {
    /// How cloth interacts with the surrounding world.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct WorldParams {
        /// Margin around cloth bounds for ground and body queries, m.
        pub query_room: f64 = 0.5, "query room" [0.01..=100., "m"];
        /// Wind polling interval for sleeping cloths, s.
        pub gust_poll: f64 = 0.25, "gust poll" [0.01..=60., "s"];
        /// Coulomb friction coefficient of cloth on ground relief.
        pub ground_grip: f32 = 0.4, "ground grip" [0.0..=10., ""];
        /// Distance from local origin before rebasing cloth coordinates, m.
        pub rebase_dist: f64 = 64., "rebase distance" [1.0..=1e6, "m"];
        /// Body speed above which motion is treated as a teleport, m/s.
        pub teleport_speed: f64 = 100., "teleport speed" [1.0..=1e6, "m/s"];
        /// Subdivisions along the longer cloth axis for world wind sampling.
        pub wind_grid_div: usize = 8, "wind grid divisions" [1.0..=64., "", 1.];
        /// Relative upward push share identifying a body hanging in a sleeping sheet.
        pub hang_share: f64 = 0.03, "hang share" [0.0..=0.5, ""];
        /// Speed threshold below which a body under sleeping cloth counts as still, m/s.
        pub slow_body: f32 = 0.01, "slow body" [0.0..=1., "m/s"];
    }
}

params! {
    /// Rope links and tent pegs left behind when a cord tears.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct CordSpec {
        /// Rope cross-section radius, m.
        pub rope_radius: f64 = 0.004, "rope thickness" [1e-4..=0.1, unit::MILLIMETRE];
        /// Bulk rope density, kg/m³.
        pub rope_density: f64 = 950., "rope density" [1.0..=2e4, "kg/m³"];
        /// Maximum rigid link length along a torn cord, m.
        pub link_len: f64 = 0.08, "length of a link" [0.01..=10., unit::CENTIMETRE];
        /// Self-supporting cantilever length that sets joint friction, m.
        pub cantilever_stand: f64 = 0.05, "stiffness length" [0.0..=10., unit::CENTIMETRE];
        /// Visual radius of the cloth scrap crumpled at the torn cord tip, m.
        pub scrap_radius: f64 = 0.01, "scrap size" [1e-4..=1., unit::MILLIMETRE];
        /// Tent peg cylinder radius, m.
        pub peg_radius: f64 = 0.008, "peg thickness" [1e-3..=1., unit::MILLIMETRE];
        /// Tent peg cylinder half-length, m.
        pub peg_half_len: f64 = 0.15, "peg half length" [0.01..=10., unit::CENTIMETRE];
        /// Peg protrusion above the ground surface, m.
        pub peg_out: f64 = 0.06, "peg above ground" [0.0..=20., unit::CENTIMETRE];
        /// Height above ground where the cord is tied around the peg, m.
        pub tied_height: f64 = 0.03, "cord tied at" [0.0..=20., unit::CENTIMETRE];
        /// Tent peg material density, kg/m³.
        pub peg_density: f64 = 7850., "peg density" [1.0..=3e4, "kg/m³"];
    }
}

impl CordSpec {
    /// Effective link length, at least four rope radii so capsules stay well-formed.
    pub fn effective_link_len(&self) -> f64 {
        self.link_len.max(2. * 2. * self.rope_radius)
    }
    /// Ordered `(peg_out, tied_height)` clamped within the peg length.
    pub fn peg_heights(&self) -> (f64, f64) {
        let out = self.peg_out.clamp(0., 2. * self.peg_half_len);
        (out, self.tied_height.clamp(0., out))
    }
}

params! {
    /// Defaults for articulated rigs, dangling strands and garment fabric presets.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct StrandParams {
        /// Bone speed above which a rig treats motion as a snap teleport, m/s.
        pub rig_max_speed: f64 = 50., "rig max speed" [1.0..=1e4, "m/s"];
        /// Default longest substep for strands, s.
        pub strand_max_step: f32 = 1. / 240., "strand max step" [1e-4..=1. / 60., "s"];
        /// Minimum backtracking fraction in strand Newton line search.
        pub strand_backtrack_min: f64 = 0.02, "strand backtrack min" [1e-3..=0.5, ""];
        /// Rounding slack for substep count ceiling.
        pub step_slack: f32 = 0.9999, "step slack" [0.9..=1., ""];
        /// Strap linear mass density, kg/m.
        pub strap_mass_per_m: f32 = 0.03, "strap mass" [1e-4..=10., "kg/m"];
        /// Strap axial stiffness, N.
        pub strap_stretch: f32 = 6e4, "strap stretch" [1.0..=1e7, "N"];
        /// Strap bending rigidity, N m².
        pub strap_bend: f32 = 2e-4, "strap bend" [0.0..=1., "N m²"];
        /// Strap contact and drag radius, m.
        pub strap_radius: f32 = 0.004, "strap radius" [1e-4..=0.1, unit::MILLIMETRE];
        /// Cylinder cross-flow drag coefficient for straps and laces.
        pub strand_drag: f32 = 1.2, "strand drag" [0.0..=5., ""];
        /// Coulomb friction coefficient for straps and laces.
        pub strand_grip: f32 = 0.35, "strand grip" [0.0..=5., ""];
        /// Axial damping time for straps and laces, s.
        pub strand_stretch_loss: f32 = 0.005, "strand stretch loss" [0.0..=1., "s"];
        /// Lace linear mass density, kg/m.
        pub lace_mass_per_m: f32 = 0.008, "lace mass" [1e-4..=10., "kg/m"];
        /// Lace axial stiffness, N.
        pub lace_stretch: f32 = 4e3, "lace stretch" [1.0..=1e7, "N"];
        /// Lace bending rigidity, N m².
        pub lace_bend: f32 = 2e-5, "lace bend" [0.0..=1., "N m²"];
        /// Lace contact and drag radius, m.
        pub lace_radius: f32 = 0.002, "lace radius" [1e-4..=0.1, unit::MILLIMETRE];
        /// Strap water absorption at full soak, kg/kg.
        pub strap_water_hold: f32 = 0.15, "strap water hold" [0.0..=5., ""];
        /// Lace water absorption at full soak, kg/kg.
        pub lace_water_hold: f32 = 1.8, "lace water hold" [0.0..=5., ""];
        /// Wet bending stiffness reduction on absorbent strands.
        pub strand_wet_soften: f32 = 0.35, "strand wet soften" [0.0..=0.9, unit::PERCENT];
        /// Minimum water hold for a strand to soften when wet, kg/kg.
        pub strand_wet_threshold: f32 = 0.3, "strand soften hold" [0.0..=5., ""];
        /// Relative speed below which strand contact settling damps micro-jitter, m/s.
        pub contact_calm_speed: f32 = 0.15, "strand contact calm" [1e-3..=5., "m/s"];
        /// Relative speed below which anchor-relative strand swing settling acts, m/s.
        pub swing_calm_speed: f32 = 0.6, "strand swing calm" [1e-3..=10., "m/s"];
        /// Waterproof outdoor jacket shell presets.
        pub shell: ShellFabric = ShellFabric::default(), "shell fabric";
        /// Jersey and fleece knit presets.
        pub knit: KnitFabric = KnitFabric::default(), "knit fabric";
        /// Woven Dacron sailcloth presets.
        pub sailcloth: SailclothFabric = SailclothFabric::default(), "sailcloth fabric";
    }
}

params! {
    /// Waterproof outdoor jacket shell, ~180 g/m².
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct ShellFabric {
        /// Areal mass, kg/m².
        pub weight: f64 = 0.18, "weight" [0.01..=2., "kg/m²"];
        /// Thickness, m.
        pub thick: f64 = 0.7e-3, "thickness" [1e-4..=0.02, unit::MILLIMETRE];
        /// Warp tensile stiffness, N/m.
        pub stretch_warp: f64 = 4.5e4, "warp stretch" [100.0..=1e6, "N/m"];
        /// Weft tensile stiffness, N/m.
        pub stretch_weft: f64 = 4e4, "weft stretch" [100.0..=1e6, "N/m"];
        /// Warp bending rigidity, N m.
        pub bend_warp: f64 = 35e-6, "warp bend" [1e-7..=1e-2, "N m"];
        /// Weft bending rigidity, N m.
        pub bend_weft: f64 = 30e-6, "weft bend" [1e-7..=1e-2, "N m"];
        /// Bias bending rigidity, N m.
        pub bend_bias: f64 = 28e-6, "bias bend" [1e-7..=1e-2, "N m"];
        /// In-plane shear stiffness, N/m.
        pub shear: f64 = 220., "shear" [1.0..=1e4, "N/m"];
        /// Tear strength, N/m.
        pub strength: f64 = 1.5e4, "strength" [100.0..=1e6, "N/m"];
        /// Cloth-on-cloth friction.
        pub grip_self: f64 = 0.35, "self grip" [0.0..=2., ""];
        /// Cloth-on-body friction.
        pub grip_body: f64 = 0.25, "body grip" [0.0..=2., ""];
        /// Water absorbed at full soak, kg/kg.
        pub water_hold: f64 = 0.05, "water hold" [0.0..=5., ""];
        /// Fiber solid density, kg/m³.
        pub fiber_density: f64 = 1140., "fiber density" [500.0..=3000., "kg/m³"];
    }
}

params! {
    /// Midweight jersey or fleece knit, lower stretch and shear stiffness.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct KnitFabric {
        /// Areal mass, kg/m².
        pub weight: f64 = 0.22, "weight" [0.01..=2., "kg/m²"];
        /// Thickness, m.
        pub thick: f64 = 1.5e-3, "thickness" [1e-4..=0.02, unit::MILLIMETRE];
        /// Warp tensile stiffness, N/m.
        pub stretch_warp: f64 = 2.5e3, "warp stretch" [100.0..=1e6, "N/m"];
        /// Weft tensile stiffness, N/m.
        pub stretch_weft: f64 = 1.8e3, "weft stretch" [100.0..=1e6, "N/m"];
        /// Crimp strain before yarns pull straight.
        pub crimp: f64 = 0.03, "crimp" [0.0..=0.2, ""];
        /// Warp bending rigidity, N m.
        pub bend_warp: f64 = 12e-6, "warp bend" [1e-7..=1e-2, "N m"];
        /// Weft bending rigidity, N m.
        pub bend_weft: f64 = 9e-6, "weft bend" [1e-7..=1e-2, "N m"];
        /// Bias bending rigidity, N m.
        pub bend_bias: f64 = 10e-6, "bias bend" [1e-7..=1e-2, "N m"];
        /// In-plane shear stiffness, N/m.
        pub shear: f64 = 35., "shear" [1.0..=1e4, "N/m"];
        /// Tear strength, N/m.
        pub strength: f64 = 6e3, "strength" [100.0..=1e6, "N/m"];
        /// Cloth-on-cloth friction.
        pub grip_self: f64 = 0.5, "self grip" [0.0..=2., ""];
        /// Cloth-on-body friction.
        pub grip_body: f64 = 0.4, "body grip" [0.0..=2., ""];
        /// Water absorbed at full soak, kg/kg.
        pub water_hold: f64 = 2.5, "water hold" [0.0..=5., ""];
    }
}

params! {
    /// Woven Dacron sailcloth, ~240 g/m², stiff warp, weft and shear.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SailclothFabric {
        /// Areal mass, kg/m².
        pub weight: f64 = 0.24, "weight" [0.01..=2., "kg/m²"];
        /// Thickness, m.
        pub thick: f64 = 0.5e-3, "thickness" [1e-4..=0.02, unit::MILLIMETRE];
        /// Warp tensile stiffness, N/m.
        pub stretch_warp: f64 = 2.5e5, "warp stretch" [100.0..=1e7, "N/m"];
        /// Weft tensile stiffness, N/m.
        pub stretch_weft: f64 = 2e5, "weft stretch" [100.0..=1e7, "N/m"];
        /// Crimp strain before yarns pull straight.
        pub crimp: f64 = 0.004, "crimp" [0.0..=0.2, ""];
        /// Warp bending rigidity, N m.
        pub bend_warp: f64 = 80e-6, "warp bend" [1e-7..=1e-2, "N m"];
        /// Weft bending rigidity, N m.
        pub bend_weft: f64 = 65e-6, "weft bend" [1e-7..=1e-2, "N m"];
        /// Bias bending rigidity, N m.
        pub bend_bias: f64 = 60e-6, "bias bend" [1e-7..=1e-2, "N m"];
        /// In-plane shear stiffness, N/m.
        pub shear: f64 = 1.5e3, "shear" [1.0..=1e5, "N/m"];
        /// Tear strength, N/m.
        pub strength: f64 = 4e4, "strength" [100.0..=1e6, "N/m"];
        /// Cloth-on-cloth friction.
        pub grip_self: f64 = 0.3, "self grip" [0.0..=2., ""];
        /// Cloth-on-body friction.
        pub grip_body: f64 = 0.25, "body grip" [0.0..=2., ""];
        /// Water absorbed at full soak, kg/kg.
        pub water_hold: f64 = 0.12, "water hold" [0.0..=5., ""];
        /// Dacron (polyester) fiber solid density, kg/m³.
        pub fiber_density: f64 = 1380., "fiber density" [500.0..=3000., "kg/m³"];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::params::{Board, Tuned};

    #[test]
    fn defaults_are_todays_values_and_within_bounds() {
        let mut tuned = Tuned::new(ClothParams::default());
        let mut board = Board::default();
        board.read(&mut tuned);
        let astray: Vec<_> = board.astray().map(|r| r.path.clone()).collect();
        assert!(astray.is_empty(), "defaults outside range: {astray:?}");
        assert_eq!(
            (tuned.physics.air_density, tuned.physics.plate_drag),
            (1.2, 1.17)
        );
        assert_eq!(
            (tuned.solver.max_step, tuned.solver.thread_turns),
            (1. / 240., 8)
        );
        assert_eq!(
            (tuned.world.rebase_dist, tuned.cord.rope_radius),
            (64., 0.004)
        );
        assert_eq!(tuned.cord.tied_height, 0.03);
        assert_eq!(
            (
                tuned.wet.water_density,
                tuned.wet.soak_rate,
                tuned.wet.dry_rate,
                tuned.wet.wick_diffusivity,
                tuned.wet.bend_soften,
                tuned.wet.wet_damping,
                tuned.wet.cling_pa,
                tuned.wet.water_drag,
            ),
            (1000., 1.4, 0.008, 3e-4, 0.45, 3.0, 18.0, 1.4)
        );
        assert_eq!(
            (
                tuned.tear.enabled,
                tuned.tear.strength_scale,
                tuned.tear.notch_factor,
                tuned.tear.eyelet_notch,
                tuned.tear.jaggedness,
            ),
            (true, 1.0, 2.8, true, 0.16)
        );
    }

    #[test]
    fn tuning_wet_and_tear_defaults_are_within_bounds() {
        let mut tuned = Tuned::new(Tuning::default());
        let mut board = Board::default();
        board.read(&mut tuned);
        let astray: Vec<_> = board.astray().map(|r| r.path.clone()).collect();
        assert!(
            astray.is_empty(),
            "tuning defaults outside range: {astray:?}"
        );
        assert_eq!(tuned.wet, WetParams::default());
        assert_eq!(tuned.tear, TearParams::default());
        for b in [
            {
                let mut t = Tuned::new(WetAtmosphere::default());
                let mut bd = Board::default();
                bd.read(&mut t);
                bd
            },
            {
                let mut t = Tuned::new(FabricWetPresets::default());
                let mut bd = Board::default();
                bd.read(&mut t);
                bd
            },
            {
                let mut t = Tuned::new(OutfitSpec::default());
                let mut bd = Board::default();
                bd.read(&mut t);
                bd
            },
        ] {
            let bad: Vec<_> = b.astray().map(|r| r.path.clone()).collect();
            assert!(bad.is_empty(), "preset defaults outside range: {bad:?}");
        }
    }

    #[test]
    fn ordering_helpers_keep_pairs_consistent() {
        let s = Solver {
            max_step: 1e-3,
            min_step: 5e-3,
            split_strain: 1e-3,
            calm_strain: 5e-3,
            ..Default::default()
        };
        let (min_s, max_s) = s.step_bounds();
        assert!(min_s <= max_s && min_s > 0.);
        let (calm, split) = s.strain_bounds();
        assert!(calm <= split);
        let p = Physics {
            stall_start: 0.4,
            stall_end: 0.2,
            ..Default::default()
        };
        let [a, b] = p.stall();
        assert!(b > a);
        let c = CordSpec {
            peg_half_len: 0.05,
            peg_out: 0.5,
            tied_height: 0.4,
            rope_radius: 0.01,
            link_len: 0.01,
            ..Default::default()
        };
        let (out, tied) = c.peg_heights();
        assert!(tied <= out && out <= 2. * c.peg_half_len);
        assert!(c.effective_link_len() >= 4. * c.rope_radius);
    }
}
