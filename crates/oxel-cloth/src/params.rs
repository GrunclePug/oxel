//! The numbers that decide how cloth, cords and their world behave, gathered so that
//! they can be changed while it runs. The defaults are what the solver is tuned and
//! tested with. `sanitized` brings any set of them within bounds where nothing divides
//! by zero or grows without end. Within the bounds not every mix is a good one.
//!
//! All in SI units. What is not a number becomes the default.

/// The number between the bounds that is nearest to `x`, or `else_` for what is not one.
fn within(x: f32, [low, high]: [f32; 2], else_: f32) -> f32 {
    if x.is_nan() {
        else_
    } else {
        x.clamp(low, high)
    }
}
fn within64(x: f64, [low, high]: [f64; 2], else_: f64) -> f64 {
    if x.is_nan() {
        else_
    } else {
        x.clamp(low, high)
    }
}

/// How cloth meets air, gives way when pushed, tears and is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// kg/m³, for a cloth that no world tells of its air. 0 for one in nothing.
    pub air_density: f32,
    /// Drag of a flat plate square to the flow, Hoerner 1965.
    pub plate_drag: f32,
    /// Friction of both faces together, Hoerner 1965.
    pub skin_friction: f32,
    /// Least part of a cloth that counts as facing the same way.
    pub min_open: f32,
    /// Strain at which a piece as long as a link has buckled.
    pub buckle_strain: f32,
    /// How much faster than in proportion a pushed link pushes back.
    pub crush_cubic: f32,
    /// N/m with which an eyelet holds.
    pub eyelet_firm: f32,
    /// Seconds over which a load has to last to tear something.
    pub tear_window: f32,
    /// How much of what its point weighs goes with an eyelet that tears out.
    pub scrap_share: f32,
    /// How far from its triangles the drawn surface goes at most, by the length of
    /// a cell.
    pub mesh_bulge: f32,
}
impl Default for Physics {
    fn default() -> Self {
        Self {
            air_density: 1.2,
            plate_drag: 1.17,
            skin_friction: 0.0125,
            min_open: 0.05,
            buckle_strain: 0.05,
            crush_cubic: 3.0,
            eyelet_firm: 2e5,
            tear_window: 0.02,
            scrap_share: 0.25,
            mesh_bulge: 0.15,
        }
    }
}
impl Physics {
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        Self {
            air_density: within(self.air_density, [0., 1100.], d.air_density),
            plate_drag: within(self.plate_drag, [0., 5.], d.plate_drag),
            skin_friction: within(self.skin_friction, [0., 1.], d.skin_friction),
            min_open: within(self.min_open, [1e-3, 1.], d.min_open),
            buckle_strain: within(self.buckle_strain, [1e-3, 0.5], d.buckle_strain),
            crush_cubic: within(self.crush_cubic, [0., 100.], d.crush_cubic),
            eyelet_firm: within(self.eyelet_firm, [1., 1e7], d.eyelet_firm),
            tear_window: within(self.tear_window, [0., 1.], d.tear_window),
            scrap_share: within(self.scrap_share, [0.01, 1.], d.scrap_share),
            mesh_bulge: within(self.mesh_bulge, [0., 1.], d.mesh_bulge),
        }
    }
}

/// How the solver of cloth works through time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solver {
    /// Longest step, s.
    pub max_step: f32,
    /// No step gets shorter than this for a load that comes quickly, s.
    pub min_step: f32,
    /// Into how many a step is split at most for such a load.
    pub max_substeps: usize,
    /// How often a cloth looks what of it can meet a body, s.
    pub meet_period: f32,
    /// Strain of a thread over its law at which steps are split further.
    pub split_strain: f32,
    /// Strain below which fewer steps would do, and for how long it has to stay so, s.
    pub calm_strain: f32,
    pub calm_hold: f32,
    /// Rounds that threads get at most when they whip.
    pub thread_turns: usize,
    /// By which part of their length links may be longer than their equations say.
    pub thread_tol: f32,
    /// A link counts as stiff at most this much for each kg/s² that its ends weigh.
    pub stiff_cap: f32,
    /// How much of its last push shear takes as a guess of the next one.
    pub shear_kept: f32,
    /// How far something slides before friction of a tie holds with all it has, m.
    pub tie_sticks: f32,
    /// By which part what slides on a tie is taken to slide on.
    pub tie_slides: f32,
    /// How much of the memory of how pushes changed stays for a step.
    pub trust_decay: f32,
    /// How quickly a push that changes is no longer trusted.
    pub trust_gain: f32,
    /// How often all contacts with bodies are gone through in a step.
    pub contact_rounds: usize,
    /// How far from a body a point may be and still lean on it soon, by the length
    /// of a cell.
    pub body_near: f32,
    /// How much of what it lacks in distance a layer gets back from a body in a step.
    pub body_ease: f32,
    /// How far a load moves a point in a step at most, by the thickness of the
    /// cloth, for contacts to carry it.
    pub body_light: f32,
    /// How much of a push of a body is a good guess of the next one.
    pub body_kept: f32,
    /// How long the cord is that stands for the side of a body, m.
    pub lean_far: f32,
    /// Fastest that what is too deep in a body comes out, m/s.
    pub max_push_speed: f32,
    /// Whether a cloth meets itself.
    pub self_collide: bool,
    /// Part of the thickness of the cloth that always stays between two layers.
    pub self_floor: f32,
    /// How much of what they lack in distance layers get back in a step.
    pub self_ease: f32,
    /// How much of a push between layers is a good guess of the next one.
    pub self_kept: f32,
    /// How often the gate moves pairs apart before it stops them.
    pub gate_rounds: usize,
    /// How many turns the search for places of stopped points gets.
    pub stop_turns: usize,
    /// For how many steps of its present speed a point has room until the next
    /// search, and how much more, in cells.
    pub broad_ahead: f32,
    pub broad_slack: f32,
    /// Part of what is between a stopped pair that each may come nearer by.
    pub stop_approach: f32,
    /// What is slower than this dies away, m/s, in so many seconds.
    pub calm_speed: f32,
    pub calm_time: f32,
    /// Seconds between two looks at whether a cloth moved, and looks until it sleeps.
    pub sleep_period: f32,
    pub sleep_looks: usize,
}
impl Default for Solver {
    fn default() -> Self {
        Self {
            max_step: 1. / 240.,
            min_step: 1.5 / 960.,
            max_substeps: 16,
            meet_period: 1. / 120.,
            split_strain: 0.003,
            calm_strain: 0.0015,
            calm_hold: 0.5,
            thread_turns: 8,
            thread_tol: 2e-3,
            stiff_cap: 2e4,
            shear_kept: 0.6,
            tie_sticks: 1e-5,
            tie_slides: 0.7,
            trust_decay: 0.8,
            trust_gain: 1.5,
            contact_rounds: 2,
            body_near: 0.2,
            body_ease: 0.2,
            body_light: 0.2,
            body_kept: 0.5,
            lean_far: 1.0,
            max_push_speed: 1.0,
            self_collide: true,
            self_floor: 0.1,
            self_ease: 0.2,
            self_kept: 0.8,
            gate_rounds: 12,
            stop_turns: 16,
            broad_ahead: 8.0,
            broad_slack: 0.1,
            stop_approach: 0.45,
            calm_speed: 0.1,
            calm_time: 0.1,
            sleep_period: 0.5,
            sleep_looks: 2,
        }
    }
}
impl Solver {
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let max_step = within(self.max_step, [1e-4, 1. / 60.], d.max_step);
        let split_strain = within(self.split_strain, [1e-5, 0.1], d.split_strain);
        Self {
            max_step,
            min_step: within(self.min_step, [1e-5, 1. / 60.], d.min_step).min(max_step),
            max_substeps: self.max_substeps.clamp(1, 64),
            meet_period: within(self.meet_period, [0., 0.1], d.meet_period),
            split_strain,
            calm_strain: within(self.calm_strain, [0., 0.1], d.calm_strain).min(split_strain),
            calm_hold: within(self.calm_hold, [0., 60.], d.calm_hold),
            thread_turns: self.thread_turns.clamp(1, 64),
            thread_tol: within(self.thread_tol, [1e-6, 0.1], d.thread_tol),
            stiff_cap: within(self.stiff_cap, [1., 1e5], d.stiff_cap),
            // A canvas that snaps taut shakes with 0.8 and breaks with 0.9.
            shear_kept: within(self.shear_kept, [0., 0.75], d.shear_kept),
            tie_sticks: within(self.tie_sticks, [1e-7, 1e-2], d.tie_sticks),
            // With all of it a round of Newton's method overshoots.
            tie_slides: within(self.tie_slides, [0., 0.95], d.tie_slides),
            trust_decay: within(self.trust_decay, [0., 0.99], d.trust_decay),
            trust_gain: within(self.trust_gain, [0., 100.], d.trust_gain),
            contact_rounds: self.contact_rounds.clamp(1, 16),
            body_near: within(self.body_near, [0., 2.], d.body_near),
            body_ease: within(self.body_ease, [0., 1.], d.body_ease),
            body_light: within(self.body_light, [0., 10.], d.body_light),
            body_kept: within(self.body_kept, [0., 0.95], d.body_kept),
            lean_far: within(self.lean_far, [0.1, 100.], d.lean_far),
            max_push_speed: within(self.max_push_speed, [0., 100.], d.max_push_speed),
            self_collide: self.self_collide,
            self_floor: within(self.self_floor, [1e-3, 0.5], d.self_floor),
            self_ease: within(self.self_ease, [0., 1.], d.self_ease),
            self_kept: within(self.self_kept, [0., 0.95], d.self_kept),
            gate_rounds: self.gate_rounds.clamp(1, 64),
            stop_turns: self.stop_turns.clamp(1, 64),
            broad_ahead: within(self.broad_ahead, [1., 64.], d.broad_ahead),
            broad_slack: within(self.broad_slack, [0., 2.], d.broad_slack),
            // Both of a pair come nearer, so each by less than half.
            stop_approach: within(self.stop_approach, [0., 0.49], d.stop_approach),
            calm_speed: within(self.calm_speed, [1e-4, 10.], d.calm_speed),
            calm_time: within(self.calm_time, [1e-3, 60.], d.calm_time),
            sleep_period: within(self.sleep_period, [1. / 60., 60.], d.sleep_period),
            sleep_looks: self.sleep_looks.clamp(1, 100),
        }
    }
}

/// How cloth lives in a world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldParams {
    /// How far around a cloth ground and bodies are looked up, m.
    pub query_room: f64,
    /// How often cloth that sleeps looks whether the wind has changed, s.
    pub gust_poll: f64,
    /// Coulomb friction on the ground.
    pub ground_grip: f32,
    /// How far from where its places are told a cloth goes before they are told
    /// from where it is, m.
    pub rebase_dist: f64,
    /// A body that goes faster than this was put somewhere else, m/s.
    pub teleport_speed: f64,
    /// Into how many the longer side of a cloth is split to ask for the wind.
    pub wind_grid_div: usize,
}
impl Default for WorldParams {
    fn default() -> Self {
        Self {
            query_room: 0.5,
            gust_poll: 0.25,
            ground_grip: 0.4,
            rebase_dist: 64.0,
            teleport_speed: 100.0,
            wind_grid_div: 8,
        }
    }
}
impl WorldParams {
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        Self {
            query_room: within64(self.query_room, [0.01, 100.], d.query_room),
            gust_poll: within64(self.gust_poll, [0.01, 60.], d.gust_poll),
            ground_grip: within(self.ground_grip, [0., 10.], d.ground_grip),
            rebase_dist: within64(self.rebase_dist, [1., 1e6], d.rebase_dist),
            teleport_speed: within64(self.teleport_speed, [1., 1e6], d.teleport_speed),
            wind_grid_div: self.wind_grid_div.clamp(1, 64),
        }
    }
}

/// A cord with its peg, and what is left of it when it tears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CordSpec {
    /// Half of the thickness of the rope, m, and kg/m³ of it.
    pub rope_radius: f64,
    pub rope_density: f64,
    /// The longest piece of it that does not bend, m.
    pub link_len: f64,
    /// So much of it stands out on its own before it hangs, m.
    pub cantilever_stand: f64,
    /// The scrap of cloth around the eyelet, crumpled to a ball, m.
    pub scrap_radius: f64,
    /// Half of the thickness and of the length of a peg, m.
    pub peg: [f64; 2],
    /// How much of the peg stands out of the ground, m.
    pub peg_out: f64,
    /// How high above the ground a cord is tied to it, m.
    pub tied_height: f64,
    /// kg/m³ of the peg.
    pub peg_density: f64,
}
impl Default for CordSpec {
    fn default() -> Self {
        Self {
            rope_radius: 0.004,
            rope_density: 950.0,
            link_len: 0.08,
            cantilever_stand: 0.05,
            scrap_radius: 0.01,
            peg: [0.008, 0.15],
            peg_out: 0.06,
            tied_height: 0.03,
            peg_density: 7850.0,
        }
    }
}
impl CordSpec {
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let rope_radius = within64(self.rope_radius, [1e-4, 0.1], d.rope_radius);
        let peg = [
            within64(self.peg[0], [1e-3, 1.], d.peg[0]),
            within64(self.peg[1], [0.01, 10.], d.peg[1]),
        ];
        let peg_out = within64(self.peg_out, [0., 20.], d.peg_out).min(2. * peg[1]);
        Self {
            rope_radius,
            rope_density: within64(self.rope_density, [1., 2e4], d.rope_density),
            // A link is at least as long as two of its round ends.
            link_len: within64(self.link_len, [0.01, 10.], d.link_len).max(4. * rope_radius),
            cantilever_stand: within64(self.cantilever_stand, [0., 10.], d.cantilever_stand),
            scrap_radius: within64(self.scrap_radius, [1e-4, 1.], d.scrap_radius),
            peg,
            peg_out,
            tied_height: within64(self.tied_height, [0., 20.], d.tied_height).min(peg_out),
            peg_density: within64(self.peg_density, [1., 3e4], d.peg_density),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_todays_values_and_within_bounds() {
        let (p, s) = (Physics::default(), Solver::default());
        let (w, c) = (WorldParams::default(), CordSpec::default());
        assert_eq!((p, s), (p.sanitized(), s.sanitized()));
        assert_eq!((w, c), (w.sanitized(), c.sanitized()));
        assert_eq!((p.air_density, p.plate_drag), (1.2, 1.17));
        assert_eq!((s.max_step, s.thread_turns), (1. / 240., 8));
        assert_eq!((w.rebase_dist, c.rope_radius), (64., 0.004));
        assert_eq!(c.tied_height, 0.03);
    }
    #[test]
    fn what_is_out_of_bounds_is_brought_within() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1e30, 0., 1e30] {
            let p = Physics {
                air_density: bad,
                min_open: bad,
                buckle_strain: bad,
                eyelet_firm: bad,
                ..Default::default()
            }
            .sanitized();
            let all = [p.air_density, p.min_open, p.buckle_strain, p.eyelet_firm];
            assert!(all.iter().all(|x| x.is_finite()), "{bad}: {p:?}");
            assert!(p.min_open > 0. && p.buckle_strain > 0. && p.eyelet_firm > 0.);
            let s = Solver {
                max_step: bad,
                min_step: bad,
                split_strain: bad,
                calm_strain: bad,
                calm_time: bad,
                stop_approach: bad,
                max_substeps: 0,
                thread_turns: usize::MAX,
                ..Default::default()
            }
            .sanitized();
            assert!(
                s.max_step > 0. && s.min_step > 0. && s.min_step <= s.max_step,
                "{bad}"
            );
            assert!(s.calm_strain <= s.split_strain && s.calm_time > 0., "{bad}");
            assert!(s.stop_approach < 0.5, "{bad}");
            assert_eq!((s.max_substeps, s.thread_turns), (1, 64));
        }
        let nan = Physics {
            air_density: f32::NAN,
            ..Default::default()
        };
        assert_eq!(nan.sanitized(), Physics::default());
    }
    #[test]
    fn world_and_cord_are_brought_within() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e30, 0., 1e30] {
            let w = WorldParams {
                query_room: bad,
                gust_poll: bad,
                rebase_dist: bad,
                wind_grid_div: 0,
                ..Default::default()
            }
            .sanitized();
            assert!(
                w.query_room > 0. && w.gust_poll > 0. && w.rebase_dist > 0.,
                "{bad}"
            );
            assert!(w.rebase_dist.is_finite() && w.wind_grid_div == 1, "{bad}");
            let c = CordSpec {
                rope_radius: bad,
                link_len: bad,
                peg: [bad; 2],
                peg_out: bad,
                tied_height: bad,
                ..Default::default()
            }
            .sanitized();
            assert!(
                c.rope_radius > 0. && c.link_len >= 4. * c.rope_radius,
                "{bad}"
            );
            assert!(c.peg[0] > 0. && c.peg[1] > 0., "{bad}");
            assert!(
                c.tied_height <= c.peg_out && c.peg_out <= 2. * c.peg[1],
                "{bad}"
            );
        }
    }
}
