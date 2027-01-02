//! The renderer, its look and all crafts, shared by the window and replays.
pub mod hall;

use crate::{
    craft::{Card, FLEET, Shown, coats::TrunkCoat, poles},
    drive::Desk,
    field::Report,
    film::Eye,
    looks,
    making::{Making, Step, Steps},
    maps::{Map, Site, things},
    truck::{self, Truck},
};
use anyhow::Result;
use glam::{DQuat, DVec3, Mat4};
use oxel_boat::whitewater::churn::ACROSS;
use oxel_ground::{
    Location, TruckPose,
    sky::{Lately, wind::Flow},
    wind_sea::WindSea,
};
use oxel_ground_render::{
    Actors, Casters, Churn, Flame, Gpu, Kit, Light, MeshUpload, OCCLUDERS, Occluder, Part,
    Renderer, Scene, Settings, Skylight, Solids, Style, Wake, crowd_floor::Growth,
};
use oxel_plants::woods::{self, Seen};
use oxel_scene_render::plants::{Ahead, Carpet, Grown, Moment, Nursery};
use oxel_scene_render::props::Props;
use oxel_scene_render::vehicle::coats::Layers;
use oxel_walker::draw::{Figure, Look};
use std::{
    collections::{BTreeMap, BTreeSet},
    panic::resume_unwind,
    sync::{OnceLock, mpsc::Receiver},
    thread::{self, ScopedJoinHandle},
};
use wgpu::{CommandEncoder, RenderPass, TextureFormat, TextureView};

/// What a thread of a scope has made.
fn joined<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    thread.join().unwrap_or_else(|panic| resume_unwind(panic))
}

/// All that the lab puts into the picture: the pickup with its own model, and
/// everything else as coloured shapes.
struct Cast {
    remote: BTreeMap<usize, Truck>,
    truck: Truck,
    solids: Solids,
    people: Figure,
    base_body: bool,
    /// The first shape of each craft of the fleet that has been in the world.
    first: [Option<usize>; FLEET.len()],
    /// Which shapes of its own each of them has on.
    fitted: [u64; FLEET.len()],
    hall: hall::Hall,
    grown: Grown,
    carpet: Option<Box<Carpet>>,
    poles: poles::Drawn,
    lights: Vec<Light>,
    /// What sticks to the crafts, drawn over them.
    layers: Option<Box<Layers>>,
    props: Props,
}
/// Actors that every scene needs. Coats and the forest floor come with the first report.
const COMPILE: usize = 5;
impl Cast {
    fn trucks(&self) -> impl Iterator<Item = &Truck> {
        std::iter::once(&self.truck).chain(self.remote.values())
    }
    fn trucks_mut(&mut self) -> impl Iterator<Item = &mut Truck> {
        std::iter::once(&mut self.truck).chain(self.remote.values_mut())
    }
    fn new(gpu: &Gpu, base_body: bool) -> Result<Self> {
        let (truck, people) = thread::scope(|s| {
            let people = s.spawn(|| {
                if base_body {
                    Figure::base_body(gpu)
                } else {
                    Figure::new(gpu)
                }
            });
            (Truck::new(gpu), joined(people))
        });
        Ok(Self {
            base_body,
            ..Self::of(truck?, people?)
        })
    }
    /// One that has the shaders of all and nothing to draw with them.
    #[cfg(test)]
    fn bare(gpu: &Gpu) -> Result<Self> {
        Ok(Self::of(Truck::bare(gpu), Figure::from_glb(gpu, &[])?))
    }
    /// Empty copy sharing bind-group layouts with this cast so a background thread
    /// can compile pipelines that [`Self::follow_style`] adopts without recompiling.
    fn bare_for(&self, gpu: &Gpu, [coats, undergrowth]: [bool; 2]) -> Self {
        let mut cast = Self::of(self.truck.another(gpu), self.people.bare_like(gpu));
        cast.grown.crowd = self.grown.crowd.bare_like();
        cast.props = self.props.bare_like();
        cast.layers = coats.then(Box::default);
        cast.carpet = undergrowth.then(Box::default);
        cast
    }
    /// Adopt pipelines compiled on [`Self::bare_for`] without stalling the render thread.
    fn follow_style(&mut self, gpu: &Gpu, donor: &Self, rays: bool) {
        self.truck.follow_style(&donor.truck, rays);
        for other in self.remote.values_mut() {
            other.follow_style(&self.truck, rays);
        }
        self.people.follow_style(&donor.people);
        self.solids.follow_style(&donor.solids, rays);
        self.grown.crowd.follow_style(&donor.grown.crowd, rays);
        self.props.follow_style(&donor.props, rays);
        if let Some(src) = &donor.carpet {
            let dst = self.carpet.get_or_insert_with(Box::default);
            dst.floor.follow_style(&src.floor);
        } else if self.carpet.take().is_some() {
            self.hall.forget_meadow();
        }
        if let Some(src) = &donor.layers {
            let dst = self.layers.get_or_insert_with(Box::default);
            dst.coats.follow_style(&gpu.device, &src.coats, rays);
        } else {
            self.layers = None;
        }
    }
    fn of(truck: Truck, people: Figure) -> Self {
        Self {
            truck,
            people,
            base_body: false,
            solids: Solids::default(),
            remote: Default::default(),
            first: [None; FLEET.len()],
            fitted: [0; FLEET.len()],
            hall: Default::default(),
            grown: Default::default(),
            carpet: None,
            poles: Default::default(),
            lights: Vec::new(),
            layers: None,
            props: Default::default(),
        }
    }
    /// The first shape of a craft of the fleet. Only what is in the world gets to the card.
    fn shapes(&mut self, gpu: &Gpu, craft: usize) -> usize {
        *self.first[craft].get_or_insert_with(|| {
            let numbers: Vec<_> = (FLEET[craft].shapes)()
                .iter()
                .map(|shape| shape.upload(gpu, &mut self.solids))
                .collect();
            // Some have none, as the pickup, and then no part asks for one.
            numbers.first().copied().unwrap_or_default()
        })
    }
    fn features(&mut self, kit: &Kit<'_>, coats: bool, undergrowth: bool) -> Result<()> {
        if !coats {
            self.layers = None;
        } else if self.layers.is_none() {
            let mut layers = Box::<Layers>::default();
            layers.coats.restyle(kit)?;
            self.layers = Some(layers);
        }
        if !undergrowth {
            if self.carpet.take().is_some() {
                self.hall.forget_meadow();
            }
        } else if self.carpet.is_none() {
            let mut carpet = Box::<Carpet>::default();
            carpet.floor.restyle(kit)?;
            self.carpet = Some(carpet);
        }
        Ok(())
    }
}
/// Show what sticks to the crafts and fallen trunks.
fn coat(
    layers: &mut Layers,
    gpu: &Gpu,
    crafts: &[Shown],
    visitors: &[Shown],
    tree_coats: &[TrunkCoat],
    within: Option<&Card>,
    base_body: bool,
) {
    let all = crafts
        .iter()
        .map(|c| (c, within))
        .chain(visitors.iter().map(|c| (c, None)))
        .flat_map(|(craft, inside)| {
            let first = inside == Some(craft.card);
            let main = craft
                .coats
                .as_deref()
                .filter(|_| !base_body || !craft.card.is_person())
                .map(|parts| {
                    (
                        craft,
                        parts,
                        craft.coat_from.as_ref(),
                        None,
                        first && craft.card.is_person(),
                    )
                });
            let rider = craft
                .rider_coats
                .as_deref()
                .zip(craft.seated.first())
                .filter(|_| !base_body)
                .map(|(parts, pose)| (craft, parts, craft.rider_from.as_ref(), Some(pose), first));
            main.into_iter().chain(rider)
        });
    let visible = |part, hidden| !(hidden && part == crate::craft::coats::PERSON_HEAD);
    let worn =
        all.clone()
            .flat_map(|(_, parts, _, _, hide)| {
                parts.iter().enumerate().filter_map(move |(part, coated)| {
                    coated.as_ref().filter(|_| visible(part, hide))
                })
            })
            .chain(tree_coats.iter().map(|t| &t.coated));
    layers.retain(worn);
    for (craft, coats, previous, seated, hide_head) in all {
        // A rider and a pedestrian share a garment palette. A seat already
        // has a complete pose. Solve a walking pose once for all segments.
        let walking = craft.person.as_ref().map(|p| p.pose());
        let body = seated.or(walking.as_ref());
        let mut worn = [0; oxel_walker::draw::SEGMENTS.len()];
        let mut count = 0;
        for (part, coated) in coats.iter().enumerate() {
            if !visible(part, hide_head) {
                continue;
            }
            let Some(coated) = coated else { continue };
            let sample = coated.sample(previous, part);
            if let Some(pose) = body {
                worn[count] =
                    layers.show(gpu, coated, sample, pose.place, DQuat::IDENTITY.to_array());
                count += 1;
            } else {
                let (at, turn) = craft.place(part);
                layers.show(gpu, coated, sample, at, turn);
            }
        }
        if let Some(pose) = body.filter(|_| layers.coats.needs_pose(&worn[..count])) {
            let mut bounds =
                oxel_ground_render::Ball::enclosing(&pose.joints.map(|j| j.at.map(|v| v as f32)));
            // Out to the outside of the pack behind the hips.
            bounds.radius += 0.40;
            layers.coats.pose(
                gpu,
                &worn[..count],
                &oxel_scene_render::coat::Pose {
                    bounds,
                    joints: std::sync::Arc::new(oxel_walker::draw::coat_joints(pose)),
                },
            );
        }
        if seated.is_none() {
            for wheel in &craft.contacts {
                let (part, load) = (wheel.part, wheel.press);
                if let Some(Some(coated)) = coats.get(part) {
                    layers.press(coated, load);
                }
            }
        }
    }
    for trunk in tree_coats {
        layers.show(gpu, &trunk.coated, trunk.sample(), trunk.at, trunk.turn);
    }
}
impl Cast {
    fn show(
        &mut self,
        gpu: &Gpu,
        crafts: &[Shown],
        poles: &[poles::Seen],
        desk: &Desk,
        remote: Option<&crate::join::Remote>,
    ) {
        let mut parts = self.poles.parts(gpu, &mut self.solids, poles);
        let visitors = remote.map_or(&[][..], |r| r.guests.as_slice());
        let key = |craft: &Shown, ci: usize, pi: usize| {
            ((craft.placed.wrapping_add(1)) << 32) | ((ci as u64 + 1) << 16) | (pi as u64 + 1)
        };
        for (ci, craft) in crafts.iter().chain(visitors).enumerate() {
            if let Some(i) = FLEET.iter().position(|card| card == craft.card) {
                let first = self.shapes(gpu, i);
                if let Some((stamp, own)) = &craft.fitted
                    && self.fitted[i] != *stamp
                {
                    self.fitted[i] = *stamp;
                    for (k, s) in own.iter().enumerate() {
                        self.solids.reshape(gpu, first + k, &s.corners, &s.indices);
                    }
                }
                parts.extend(craft.parts.iter().enumerate().map(|(pi, part)| Part {
                    key: key(craft, ci, pi),
                    shape: first + part.shape,
                    ..*part
                }));
            } else {
                parts.extend(self.hall.parts(gpu, &mut self.solids, craft, &desk.hall));
            }
        }
        if let Some(r) = remote {
            parts.extend(self.poles.parts(gpu, &mut self.solids, &r.timber));
        }
        self.solids.show(parts);
        self.lights.clear();
        for (ci, craft) in crafts.iter().chain(visitors).enumerate() {
            for wheel in &craft.contacts {
                let (part, load) = (wheel.part, wheel.press);
                self.solids.press(key(craft, ci, part), load);
            }
            self.lights.extend_from_slice(&craft.lights);
        }
        let within = desk.in_a_head().then_some(desk.craft);
        self.people.show(
            &people(crafts, within)
                .chain(people(visitors, None))
                .collect::<Vec<_>>(),
        );
    }
}
/// Everybody on foot, and then whoever sits in something. `within` is the craft that the
/// player looks out of with the eyes of whoever is there. Their head would only be in the way.
fn people(crafts: &[Shown], within: Option<&Card>) -> impl Iterator<Item = Look> {
    let first_person = move |craft: &Shown| {
        within == Some(craft.card) || within.is_some_and(|w| w.bench && craft.card.is_person())
    };
    let looks = crafts.iter().enumerate().filter_map(move |(ci, craft)| {
        let shown = craft.person.as_ref()?;
        let pose = shown.pose();
        let ground = craft
            .ground
            .map(|(at, normal)| (at.relative_to(pose.place), normal));
        let key = ((craft.placed.wrapping_add(1)) << 32) | (ci as u64 + 1);
        Some(Look {
            key,
            shovel: shown.shovel,
            first_person: first_person(craft),
            ground,
            ..Look::new(pose)
        })
    });
    let seats = crafts.iter().enumerate().flat_map(move |(ci, craft)| {
        craft.seated.iter().enumerate().map(move |(n, pose)| Look {
            key: ((craft.placed.wrapping_add(1)) << 32) | ((n as u64 + 1) << 16) | (ci as u64 + 1),
            first_person: n == 0 && first_person(craft),
            ..Look::new(*pose)
        })
    });
    looks.chain(seats)
}
impl Actors for Cast {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        // Each compiles shaders of its own.
        let all: [Option<&mut (dyn Actors + Send)>; COMPILE + 2] = [
            Some(&mut self.truck),
            Some(&mut self.people),
            Some(&mut self.solids),
            self.carpet.as_mut().map(|c| &mut c.floor as _),
            self.layers.as_mut().map(|l| &mut l.coats as _),
            Some(&mut self.props),
            Some(&mut self.grown.crowd),
        ];
        let done = thread::scope(|s| {
            all.map(|actor| {
                actor.map(|one| s.spawn(move || kit.gpu.compiling.one(|| one.restyle(kit))))
            })
            .map(|job| job.map(joined))
        });
        done.into_iter().flatten().collect::<Result<()>>()?;
        // Style can change between placing this picture and drawing it.
        for other in self.remote.values_mut() {
            other.follow_style(&self.truck, kit.rays);
        }
        Ok(())
    }
    fn resolve(&mut self, cmd: &mut CommandEncoder, meter: &mut oxel_ground_render::Meter) {
        if let Some(layers) = &mut self.layers {
            layers.coats.resolve(cmd, meter);
        }
    }
    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        for truck in self.trucks_mut() {
            truck.prepare(gpu, scene);
        }
        self.people.prepare(gpu, scene);
        self.solids.prepare(gpu, scene);
        if let Some(layers) = &mut self.layers {
            layers.coats.prepare(gpu, scene);
        }
        self.props.prepare(gpu, scene);
        self.grown.crowd.prepare(gpu, scene);
    }
    fn light(&mut self, gpu: &Gpu, scene: &Scene<'_>, maps: &[Mat4; 4]) {
        self.solids.light(gpu, scene, maps);
        for truck in self.trucks_mut() {
            truck.light(gpu, scene, maps);
        }
        self.people.light(gpu, scene, maps);
        if let Some(layers) = &mut self.layers {
            layers.coats.light(gpu, scene, maps);
        }
        self.props.light(gpu, scene, maps);
        self.grown.crowd.light(gpu, scene, maps);
    }
    fn counts(&self) -> oxel_ground_render::Visibility {
        let mut count = self.solids.counts();
        for visitor in self.trucks() {
            count += visitor.counts();
        }
        count += self.people.counts();
        count += self.props.counts();
        count += self.grown.crowd.counts();
        if let Some(layers) = &self.layers {
            count.eye += layers.coats.counts().eye;
        }
        count
    }
    fn lights(&self, out: &mut Vec<Light>) {
        for truck in self.trucks() {
            truck.lights(out);
        }
        out.extend_from_slice(&self.lights);
    }
    fn cast(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        casters: &mut Casters,
    ) {
        for truck in self.trucks_mut() {
            truck.cast(gpu, cmd, scene, casters);
        }
        self.people.cast(gpu, cmd, scene, casters);
        self.solids.cast(gpu, cmd, scene, casters);
        if let Some(layers) = &mut self.layers {
            layers.coats.cast(gpu, cmd, scene, casters);
        }
        self.props.cast(gpu, cmd, scene, casters);
        self.grown.crowd.cast(gpu, cmd, scene, casters);
        if self.floored() {
            casters.crowned();
        }
    }
    fn floored(&self) -> bool {
        self.carpet.as_ref().is_some_and(|c| c.floor.floored())
    }
    fn floor_pressed(&self) -> bool {
        self.carpet.as_ref().is_some_and(|c| c.floor.pressed())
    }
    fn touch(&self, pass: &mut RenderPass<'_>, far: bool) {
        for truck in self.trucks() {
            truck.touch(pass, far);
        }
        self.people.touch(pass, far);
        self.solids.touch(pass, far);
        // Fallen and moved trunks press grass flat wherever they lie.
        self.grown.crowd.touch(pass, far);
    }
    fn grow(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        on: &mut Growth<'_>,
    ) {
        if let Some(carpet) = &mut self.carpet {
            carpet.floor.grow(gpu, cmd, scene, on);
        }
    }
    fn occluders(&self) -> [Option<Occluder>; OCCLUDERS] {
        self.truck.occluders()
    }
    fn support(&self) -> Option<Location> {
        self.truck.support()
    }
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        for truck in self.trucks() {
            truck.shadow(pass, cascade);
        }
        self.people.shadow(pass, cascade);
        self.solids.shadow(pass, cascade);
        self.props.shadow(pass, cascade);
        self.grown.crowd.shadow(pass, cascade);
        if let Some(carpet) = &self.carpet {
            carpet.floor.shadow(pass, cascade);
        }
    }
    fn crowns(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        self.grown.crowd.crowns(pass, cascade);
        if let Some(carpet) = &self.carpet {
            carpet.floor.crowns(pass, cascade);
        }
    }
    fn picked_totals(&self) -> Option<&wgpu::Buffer> {
        self.carpet.as_ref()?.floor.picked_totals()
    }
    fn foliage(&mut self) -> Option<&mut oxel_ground_render::Crowd> {
        Some(&mut self.grown.crowd)
    }
    fn candidates(&self, list: &mut oxel_ground_render::Candidates) {
        self.solids.candidates(list);
        self.props.candidates(list);
        self.grown.crowd.candidates(list);
        if let Some(carpet) = &self.carpet {
            carpet.floor.candidates(list);
        }
    }
    fn selected(
        &self,
        pass: &mut RenderPass<'_>,
        draws: &mut oxel_ground_render::Indirect<'_>,
        gbuf: bool,
    ) {
        for truck in self.trucks() {
            truck.selected(pass, draws, gbuf);
        }
        self.people.selected(pass, draws, gbuf);
        self.solids.selected(pass, draws, gbuf);
        if let Some(layers) = &self.layers {
            layers.coats.selected(pass, draws, gbuf);
        }
        self.props.selected(pass, draws, gbuf);
        self.grown.crowd.selected(pass, draws, gbuf);
        if let Some(carpet) = &self.carpet {
            carpet.floor.selected(pass, draws, gbuf);
        }
    }
    fn opaque(&self, pass: &mut RenderPass<'_>) {
        for truck in self.trucks() {
            truck.opaque(pass);
        }
        self.people.opaque(pass);
        self.solids.opaque(pass);
        if let Some(layers) = &self.layers {
            layers.coats.opaque(pass);
        }
        self.props.opaque(pass);
        self.grown.crowd.opaque(pass);
        if let Some(carpet) = &self.carpet {
            carpet.floor.opaque(pass);
        }
    }
    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        for truck in self.trucks() {
            truck.opaque_gbuffer(pass);
        }
        self.people.opaque_gbuffer(pass);
        self.solids.opaque_gbuffer(pass);
        if let Some(layers) = &self.layers {
            layers.coats.opaque_gbuffer(pass);
        }
        self.props.opaque_gbuffer(pass);
        self.grown.crowd.opaque_gbuffer(pass);
        if let Some(carpet) = &self.carpet {
            carpet.floor.opaque_gbuffer(pass);
        }
    }
    fn finish_picture(&mut self, encoder: &mut CommandEncoder) {
        for truck in self.trucks_mut() {
            truck.finish_picture(encoder);
        }
        self.people.finish_picture(encoder);
        self.solids.finish_picture(encoder);
        self.props.finish_picture(encoder);
        self.grown.crowd.finish_picture(encoder);
        if let Some(carpet) = &mut self.carpet {
            carpet.floor.finish_picture(encoder);
        }
        if let Some(layers) = &mut self.layers {
            layers.coats.finish_picture(encoder);
        }
    }
    fn transparent_motion(&self, pass: &mut RenderPass<'_>) {
        for truck in self.trucks() {
            truck.transparent_motion(pass);
        }
        self.solids.transparent_motion(pass);
        if let Some(layers) = &self.layers {
            layers.coats.transparent_motion(pass);
        }
    }
    fn transparent(&self, pass: &mut RenderPass<'_>) {
        for truck in self.trucks() {
            truck.transparent(pass);
        }
        self.solids.transparent(pass);
        self.people.transparent(pass);
        if let Some(layers) = &self.layers {
            layers.coats.transparent(pass);
        }
    }
}

type LearnKey = (usize, bool, [bool; 2]);

struct Learned {
    prepared: oxel_ground_render::Prepared,
    cast: Cast,
}

pub struct Stage {
    pub renderer: Renderer,
    cast: Cast,
    look: usize,
    /// Looks compiling beside the frames, ready to swap in without stalling a frame.
    learnt: BTreeMap<LearnKey, Making<Option<Learned>>>,
    /// Finished abandoned builds are reaped immediately; in-flight ones stay here until `rest`.
    abandoned: Vec<Making<Option<Learned>>>,
    /// Looks whose background compilation failed; do not retry endlessly.
    failed: BTreeSet<LearnKey>,
    /// Whose land and marks it shows, no site before the first frame.
    place: (&'static Map, Option<&'static Site>),
    epoch: u64,
    /// Wait for whatever is made beside the frames, so that each run gives the
    /// same pictures.
    pub patient: bool,
}
/// Compile a look and its actors off the render thread and return the ready pipelines.
fn learn(
    gpu: &Gpu,
    draft: oxel_ground_render::Draft,
    look: usize,
    rays: bool,
    mut cast: Cast,
) -> Result<Learned> {
    let prepared = draft.prepare(gpu, looks::style(look), rays)?;
    cast.restyle(&prepared.kit(gpu))?;
    Ok(Learned { prepared, cast })
}
/// Trees are bare and snow lies on them.
fn winter(map: &Map) -> bool {
    map.temperature < 1.
}
/// Begins with the wood that the first picture of a world shows, if one grows there.
pub fn begin(
    (map, woods): (&Map, Option<&Seen>),
    eye: Location,
    far: f64,
    nursery: &Nursery,
) -> Option<Ahead> {
    Some(Ahead::new(woods?, winter(map), eye, far, nursery))
}
/// The waves around each boat.
pub fn wakes(crafts: &[Shown]) -> Vec<Wake<'_>> {
    let all = crafts.iter().filter_map(|craft| craft.wake.as_ref());
    all.map(|w| Wake {
        at: w.at,
        cell: w.cell,
        drift: w.drift.to_array(),
        cells: &w.cells,
        stamp: w.stamp,
    })
    .collect()
}
/// The water that the craft stir, for two squares in all.
pub fn churns(crafts: &[Shown]) -> Vec<Churn<'_>> {
    let all = crafts.iter().filter_map(|craft| craft.churn.as_ref());
    all.map(|c| Churn {
        at: c.at,
        cell: c.water.cell,
        side: ACROSS,
        rim: 0.5,
        top: &c.water.top,
        flow: &c.water.flow,
        stamp: c.stamp,
        beyond: false,
    })
    .collect()
}
/// What burns behind the engines of all ships.
fn flames(crafts: &[Shown]) -> Vec<Flame> {
    crafts
        .iter()
        .flat_map(|c| c.flames.iter().map(|f| f.1))
        .collect()
}
/// The world as one frame shows it.
pub struct Picture<'a> {
    pub report: &'a Report,
    pub crafts: &'a [Shown],
    pub woods: Option<&'a woods::Seen>,
    pub tree_coats: &'a [TrunkCoat],
    pub things: Option<&'a things::Seen>,
    pub pose: TruckPose,
    pub scene: Scene<'a>,
    /// Where weather passes.
    pub sky: Skylight,
    pub lately: &'a Lately,
    /// Fetch-limited wind waves and drifting gust field from the active simulation.
    pub sea: (&'a WindSea, Flow),
}
/// The first report says which optional shaders to start with the others.
/// A replay brings its own report on the first draw.
pub struct First {
    wood: Option<Ahead>,
    coats: bool,
    undergrowth: bool,
}

impl First {
    pub fn new(report: &Report, wood: Option<Ahead>) -> Self {
        Self {
            wood,
            coats: report.features.coats,
            undergrowth: report.features.undergrowth,
        }
    }
}

impl Stage {
    pub fn new(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        desk: &Desk,
        base_body: bool,
    ) -> Result<Self> {
        Self::in_style(gpu, size, format, desk, looks::style(desk.look), base_body)
    }
    /// The same before there is a desk, for somebody who waits for it.
    pub fn open(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        (look, map, base_body): (usize, &'static Map, bool),
        (nursery, wood): (Nursery, &Receiver<First>),
        steps: &Steps,
    ) -> Result<Self> {
        nursery.opens(gpu.rays);
        let enabled = OnceLock::new();
        let (stage, first) = thread::scope(|s| {
            let stage = s.spawn(|| {
                Self::make(
                    gpu,
                    size,
                    format,
                    (look, map, base_body),
                    looks::style(look),
                    steps,
                    &enabled,
                )
            });
            let Ok(mut first) = wood.recv() else {
                // The world reports why when both workers have joined.
                steps.give_up();
                return (joined(stage), None);
            };
            let _ = enabled.set([first.coats, first.undergrowth]);
            if !steps.are_over()
                && let Some(wood) = &mut first.wood
            {
                if !first.undergrowth {
                    drop(wood.take_floor());
                }
                wood.dress(gpu);
            }
            (joined(stage), Some(first))
        });
        let mut stage = stage?;
        anyhow::ensure!(!steps.are_over(), "nobody waits for this world");
        let first = first.expect("the world sent its features");
        // Slow worlds may have missed the parallel shader batch.
        stage
            .cast
            .features(&stage.renderer.kit(gpu), first.coats, first.undergrowth)?;
        stage.cast.grown.share(nursery);
        stage.sow(gpu, first.wood);
        Ok(stage)
    }
    /// Hand over the warmed wood and floor of the next world.
    pub fn sow(&mut self, gpu: &Gpu, mut wood: Option<Ahead>) {
        if let Some(carpet) = &mut self.cast.carpet {
            carpet.sow(gpu, wood.as_mut().and_then(Ahead::take_floor));
        }
        self.cast.grown.sow(gpu, wood);
    }
    /// Take ready work from the next world's wood and floor. True when both stand.
    pub fn tend(&mut self, gpu: &Gpu) -> bool {
        let trees = self.cast.grown.tend(gpu);
        let floor = self.cast.carpet.as_deref_mut().is_none_or(Carpet::tend);
        trees && floor
    }
    /// Finish uploading visible props off the main thread before full-detail handover.
    pub fn warm_props(&mut self, gpu: &Gpu, map: &Map, things: Option<&things::Seen>) {
        let snow = if winter(map) { 0.8 } else { 0. };
        self.cast
            .props
            .show_with(gpu, things, snow, true, things::Settings::default());
    }
    /// Wait until both the wood and foreground grass/ferns stand, or until `until`.
    pub fn stand(&mut self, gpu: &Gpu, until: std::time::Instant) {
        self.cast.grown.stand(gpu, until);
        if let Some(carpet) = &mut self.cast.carpet {
            carpet.stand(until);
        }
    }
    pub fn in_style(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        desk: &Desk,
        style: Style,
        base_body: bool,
    ) -> Result<Self> {
        let place = (desk.look, desk.map, base_body);
        Self::make(
            gpu,
            size,
            format,
            place,
            style,
            &Steps::default(),
            &OnceLock::new(),
        )
    }
    fn make(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        (look, map, base_body): (usize, &'static Map, bool),
        style: Style,
        steps: &Steps,
        features: &OnceLock<[bool; 2]>,
    ) -> Result<Self> {
        gpu.compiling.expect(COMPILE as u32);
        let (renderer, cast) = thread::scope(|s| {
            let cast = s.spawn(|| Cast::new(gpu, base_body));
            Renderer::with_actors(
                gpu,
                size,
                format,
                style,
                map.sun,
                Some(truck::ACCESS),
                |kit| {
                    let mut cast = joined(cast)?;
                    let [coats, undergrowth] = features.get().copied().unwrap_or_default();
                    gpu.compiling
                        .expect(u32::from(coats) + u32::from(undergrowth));
                    cast.layers = coats.then(Box::default);
                    cast.carpet = undergrowth.then(Box::default);
                    anyhow::ensure!(!steps.are_over(), "nobody waits for this picture");
                    cast.restyle(kit)?;
                    steps.done(Step::Crafts);
                    Ok(cast)
                },
            )
        })?;
        steps.done(Step::Light);
        Ok(Self {
            renderer,
            cast,
            look,
            learnt: BTreeMap::new(),
            abandoned: Vec::new(),
            failed: BTreeSet::new(),
            place: (map, None),
            epoch: 0,
            patient: false,
        })
    }
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        commands: &mut CommandEncoder,
        view: &TextureView,
        desk: &Desk,
        picture: Picture<'_>,
    ) -> Result<MeshUpload> {
        let Picture {
            report,
            crafts,
            woods,
            tree_coats,
            things,
            pose,
            scene,
            sky,
            lately,
            sea,
        } = picture;
        self.renderer.meter.lap("scene");
        self.dress(gpu, desk, report, (crafts, woods, tree_coats, things), pose)?;
        // Until the background thread hands over the compiled pipelines, the old look stays.
        let rays = if self.patient {
            if self.look != desk.look {
                self.renderer
                    .set_style(gpu, looks::style(desk.look), &mut self.cast)?;
                self.look = desk.look;
            }
            scene.settings.rays
        } else {
            let want_actors = [report.features.coats, report.features.undergrowth];
            let have_actors = [self.cast.layers.is_some(), self.cast.carpet.is_some()];
            if self.look != desk.look {
                if let Some(learned) =
                    self.take_learned(gpu, desk.look, self.renderer.follows_rays(), want_actors)
                {
                    let active = learned.prepared.rays();
                    self.renderer.apply_prepared(gpu, learned.prepared);
                    self.cast.follow_style(gpu, &learned.cast, active);
                    self.look = desk.look;
                }
            } else {
                let want_rays = scene.settings.rays && gpu.rays;
                if (want_rays != self.renderer.follows_rays() || want_actors != have_actors)
                    && let Some(learned) = self.take_learned(gpu, self.look, want_rays, want_actors)
                {
                    let active = learned.prepared.rays();
                    self.renderer.apply_prepared(gpu, learned.prepared);
                    self.cast.follow_style(gpu, &learned.cast, active);
                }
            }
            self.renderer.follows_rays()
        };
        if scene.mesh.pieces.is_empty() {
            // Trees are made for whoever comes down, and stand there once their ground does.
            self.cast.grown.crowd.plots.clear();
        }
        self.renderer.meter.lap("truck");
        self.renderer
            .follow_clouds(gpu, Some(&sky), self.patient, report.features.clouds);
        self.renderer.weather(gpu, lately);
        self.renderer.sharpen(gpu, self.patient)?;
        self.renderer.wind_sea(sea.0, sea.1);
        self.renderer.meter.lap("weather");
        let (wakes, churns, flames) = (wakes(crafts), churns(crafts), flames(crafts));
        let settings = Settings {
            rays,
            culling: oxel_ground_render::Culling {
                view: report.features.cull_view,
                occlusion: report.features.occlusion,
                faces: report.features.hidden_faces,
                near_first: report.features.near_first,
            },
            ..scene.settings
        };
        let scene = Scene {
            wakes: &wakes,
            churns: &churns,
            flames: &flames,
            settings,
            ..scene
        };
        Ok(self
            .renderer
            .draw(gpu, commands, view, scene, &mut self.cast))
    }
    /// Start compiling `(look, rays, actors)` on a background thread and hand back
    /// its ready pipelines once finished, so switching never stalls the render thread.
    fn take_learned(
        &mut self,
        gpu: &Gpu,
        look: usize,
        rays: bool,
        actors: [bool; 2],
    ) -> Option<Learned> {
        let key = (look, rays, actors);
        let stale: Vec<_> = self.learnt.keys().copied().filter(|&k| k != key).collect();
        for old in stale {
            if let Some(making) = self.learnt.remove(&old) {
                self.abandoned.push(making);
            }
        }
        self.abandoned.retain(|m| !m.is_there());
        if self.failed.contains(&key) {
            return None;
        }
        let ready = match self.learnt.entry(key) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                let draft = self.renderer.draft();
                let cast = self.cast.bare_for(gpu, actors);
                let aside = gpu.beside();
                slot.insert(Making::start("lab-shaders", move || {
                    match learn(&aside, draft, look, rays, cast) {
                        Ok(done) => Some(done),
                        Err(error) => {
                            eprintln!("No shaders for {}: {error:#}", looks::LOOKS[look]);
                            None
                        }
                    }
                }));
                false
            }
            std::collections::btree_map::Entry::Occupied(entry) => entry.get().is_there(),
        };
        if !ready {
            return None;
        }
        if let Some(making) = self.learnt.remove(&key) {
            if let Some(done) = making.take().unwrap_or_else(|panic| resume_unwind(panic)) {
                return Some(done);
            }
            self.failed.insert(key);
        }
        None
    }
    /// Waits until no thread has the driver compile anything.
    pub fn rest(&mut self) {
        for making in std::mem::take(&mut self.learnt).into_values() {
            let _ = making.take();
        }
        for making in std::mem::take(&mut self.abandoned) {
            let _ = making.take();
        }
    }
    /// Whether that goes on for rays.
    pub fn learns(&self) -> bool {
        self.learnt
            .iter()
            .any(|((_, rays, _), m)| *rays && !m.is_there())
    }
    /// Put the map's light and all crafts where they are.
    pub fn dress(
        &mut self,
        gpu: &Gpu,
        desk: &Desk,
        report: &Report,
        (crafts, woods, tree_coats, things): (
            &[Shown],
            Option<&woods::Seen>,
            &[TrunkCoat],
            Option<&things::Seen>,
        ),
        pose: TruckPose,
    ) -> Result<()> {
        if self.patient {
            self.cast.features(
                &self.renderer.kit(gpu),
                report.features.coats,
                report.features.undergrowth,
            )?;
        } else {
            // Turning features off is free; turning them on compiles on `lab-shaders`
            // via `take_learned` in `draw` so the render thread never builds pipelines.
            if !report.features.coats {
                self.cast.layers = None;
            }
            if !report.features.undergrowth && self.cast.carpet.take().is_some() {
                self.cast.hall.forget_meadow();
            }
        }
        if self.epoch != report.epoch {
            self.epoch = report.epoch;
            self.renderer.reset();
            self.cast.truck.reset_pose();
            self.cast.remote.clear();
            self.cast.people.reset();
            self.cast.solids.reset();
            self.cast.grown.crowd.reset();
            self.cast.props.reset();
        }
        // The old world stays in view, in its own light, until the new one is ready.
        let site = Some(report.site);
        if self.place != (report.map, site) {
            if self.place.0 != report.map {
                self.renderer.set_sun(gpu, report.map.sun);
                self.cast.poles.clear();
            }
            self.place = (report.map, site);
            self.renderer.mark(gpu, &(report.map.marks)(report.site));
        }
        self.cast
            .show(gpu, crafts, &report.poles, desk, report.remote.as_deref());
        self.renderer.meter.lap("crafts");
        if let Some(layers) = &mut self.cast.layers {
            let within = desk.in_a_head().then_some(desk.craft);
            let tree_coats = if woods.is_some() { tree_coats } else { &[] };
            coat(
                layers,
                gpu,
                crafts,
                report
                    .remote
                    .as_ref()
                    .map_or(&[][..], |r| r.guests.as_slice()),
                tree_coats,
                within,
                self.cast.base_body,
            );
            layers.coats.upload(gpu);
        }
        self.renderer.meter.lap("coats");
        let snow = if winter(report.map) { 0.8 } else { 0. };
        self.cast
            .props
            .show_with(gpu, things, snow, self.patient, things::Settings::default());
        self.renderer.meter.lap("props");
        let exhibit = crafts.iter().find_map(|craft| {
            let trees = &craft.exhibit.as_ref()?.trees.as_ref()?.0;
            if let Some((first, t)) = &craft.exhibit_from
                && let Some(from) = &first.trees
            {
                return Some(from.0.towards(trees, f64::from(*t)));
            }
            Some((**trees).clone())
        });
        let cold = winter(report.map);
        let mut moment = Moment {
            epoch: report.epoch,
            winter: cold,
            laden: if cold { 0.8 } else { 0. },
            eye: desk.camera.eye(),
            wait: self.patient,
            picture: *desk.picture,
        };
        if let Some(seen) = woods.or(exhibit.as_ref()) {
            // A rig has only its planted trees. Skip the empty distant forest.
            if woods.is_none() {
                moment.picture.woods.far = 100.;
                moment.picture.woods.horizon = 100.;
            }
            self.cast.grown.show(gpu, seen, &moment);
        } else {
            self.cast.grown.clear();
        }
        if let Some(carpet) = &mut self.cast.carpet {
            if let Some(seen) = woods {
                self.cast.hall.clear_meadow(&mut carpet.floor);
                carpet.show(gpu, seen, &moment);
            } else {
                carpet.clear();
                self.cast
                    .hall
                    .meadow(gpu, &mut carpet.floor, crafts, report.epoch, desk);
            }
        }
        self.renderer.meter.lap("woods");
        let remote = report.remote.as_deref();
        let pickups = remote.map_or(&[][..], |r| r.pickups.as_slice());
        self.cast
            .remote
            .retain(|id, _| pickups.iter().any(|p| p.id == *id));
        for other in pickups {
            let truck = self
                .cast
                .remote
                .entry(other.id)
                .or_insert_with(|| self.cast.truck.another(gpu));
            truck.update(truck::State {
                pose: other.pose,
                brake: other.brake,
                paint: crate::join::paint(other.owner, report.map),
                laden: report.laden as f32,
                whole: true,
            });
        }
        let c = &desk.control;
        let nose = DQuat::from_array(pose.orientation) * DVec3::Z;
        let slows = c.throttle < 0. && nose.dot(DVec3::from_array(pose.velocity)) > 0.4;
        self.cast.truck.update(truck::State {
            pose,
            brake: c.brake || c.handbrake || slows || !desk.craft.is_pickup(),
            paint: crate::join::paint(remote.and_then(|r| r.seat), report.map),
            laden: report.laden as f32,
            whole: report.pickup,
        });
        // What sticks to its tyres gives way to the ground with them.
        if let Some(layers) = &mut self.cast.layers
            && let Some(craft) = crafts.iter().find(|c| c.card.is_pickup())
        {
            let parts = craft.coats.iter().flat_map(|c| c.iter()).skip(1).take(4);
            for (wheel, coated) in parts.enumerate() {
                if let Some(coated) = coated {
                    layers.bend(coated, self.cast.truck.bend(wheel));
                }
            }
        }
        Ok(())
    }
    pub fn eye(&mut self) -> Eye<'_> {
        Eye {
            renderer: &mut self.renderer,
            actors: &mut self.cast,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        field::{Field, tests::drives},
        options::Options,
    };
    use clap::Parser;
    use glam::DVec3;
    use oxel_ground::systems::clock::Simulation;
    use oxel_ground_render::Sun;
    use wgpu::{BackendOptions, Backends, Instance, InstanceDescriptor, NoopBackendOptions};

    #[test]
    fn nobody_looks_at_their_own_head_from_inside() {
        let opts = Options::parse_from(["test", "--map", "lake"]);
        let mut field = Field::new(opts.map, opts.site().unwrap(), 42, opts.craft);
        field.command(vec![drives(0.)]);
        field.step(1. / 60.);
        let crafts = field.state().crafts.clone();
        let hidden = |within| {
            let all = people(&crafts, within).map(|look| look.first_person);
            all.collect::<Vec<_>>()
        };
        assert_eq!(hidden(None), [false]);
        assert_eq!(hidden(Some(&FLEET[0])), [true]);
        let other = Card::find("boat").unwrap();
        assert_eq!(hidden(Some(other)), [false]);
        let mut crew = crafts
            .iter()
            .find(|c| !c.seated.is_empty())
            .unwrap()
            .clone();
        crew.card = Card::find("skiff").unwrap();
        crew.seated = vec![crew.seated[0]; 3];
        let heads = people(std::slice::from_ref(&crew), Some(crew.card))
            .map(|look| look.first_person)
            .collect::<Vec<_>>();
        assert_eq!(heads, [true, false, false]);
    }
    fn noop() -> Gpu {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::NOOP,
            backend_options: BackendOptions {
                noop: NoopBackendOptions::enabled(),
                ..Default::default()
            },
            ..InstanceDescriptor::new_without_display_handle()
        });
        Gpu::new(&instance, None).unwrap()
    }

    #[test]
    fn disabled_actors_skip_pipelines_and_floor_passes() {
        let gpu = noop();
        let renderer = Renderer::new(
            &gpu,
            [64; 2],
            TextureFormat::Rgba8UnormSrgb,
            looks::style(0),
            Sun::default(),
            Some(truck::ACCESS),
        )
        .unwrap();
        let kit = renderer.kit(&gpu);
        let mut cast = Cast::bare(&gpu).unwrap();
        assert!(cast.carpet.is_none() && cast.layers.is_none());
        cast.features(&kit, false, false).unwrap();
        assert!(!cast.floored());
        cast.features(&kit, true, true).unwrap();
        let floor = &mut cast.carpet.as_mut().unwrap().floor;
        assert!(floor.lay(&gpu, [0; 2], &[[0; 3]]));
        assert!(cast.floored());
        cast.features(&kit, true, false).unwrap();
        assert!(cast.carpet.is_none() && !cast.floored());
        assert!(cast.layers.is_some());
        cast.features(&kit, false, true).unwrap();
        assert!(cast.carpet.is_some() && !cast.floored());
        assert!(cast.layers.is_none());
    }

    #[test]
    fn joined_pickups_survive_a_change_of_style() {
        let gpu = noop();
        let mut cast = Cast::new(&gpu, false).unwrap();
        cast.remote.insert(1, cast.truck.another(&gpu));
        let renderer = Renderer::new(
            &gpu,
            [64; 2],
            TextureFormat::Rgba8UnormSrgb,
            looks::style(0),
            Sun::default(),
            Some(truck::ACCESS),
        )
        .unwrap();
        cast.restyle(&renderer.kit(&gpu)).unwrap();
        assert_eq!(cast.trucks().count(), 2);
    }

    /// wgpu's empty backend draws nothing, but it checks every shader and
    /// pipeline. So this catches what a compiler of Rust cannot see, on any
    /// machine, with or without a graphics card.
    #[test]
    fn every_look_builds_without_a_graphics_card() {
        let gpu = noop();
        let mut cast = Cast::new(&gpu, false).unwrap();
        for craft in 0..FLEET.len() {
            cast.shapes(&gpu, craft);
        }
        let sun = oxel_ground_render::Sun::default();
        for look in 0..looks::LOOKS.len() {
            let mut renderer = Renderer::new(
                &gpu,
                [64; 2],
                TextureFormat::Rgba8UnormSrgb,
                looks::style(look),
                sun,
                Some(truck::ACCESS),
            )
            .unwrap_or_else(|error| panic!("{}: {error:?}", looks::LOOKS[look]));
            cast.features(&renderer.kit(&gpu), true, true)
                .unwrap_or_else(|error| panic!("{}: {error:?}", looks::LOOKS[look]));
            cast.restyle(&renderer.kit(&gpu))
                .unwrap_or_else(|error| panic!("{}: {error:?}", looks::LOOKS[look]));
            for rays in [false, true] {
                let donor = cast.bare_for(&gpu, [true; 2]);
                let learned =
                    learn(&gpu, renderer.draft(), look, rays, donor).unwrap_or_else(|error| {
                        panic!("{} (rays={rays}): {error:?}", looks::LOOKS[look])
                    });
                let active = learned.prepared.rays();
                renderer.apply_prepared(&gpu, learned.prepared);
                cast.follow_style(&gpu, &learned.cast, active);
            }
        }
    }

    #[test]
    fn live_stage_builds_no_pipelines_on_draw_thread_after_load() {
        let gpu = noop();
        let opts = Options::parse_from(["test", "--map", "grounds"]);
        let site = opts.site().unwrap();
        let mut field = Field::new(opts.map, site, 42, opts.craft);
        field.command(vec![drives(0.)]);
        field.step(1. / 60.);
        let mut report = field.state();
        let crafts = report.crafts.clone();
        let pose = field.world.pose();
        let mut desk = Desk::new(&opts, site, &crafts[0]);
        let mut stage = Stage::in_style(
            &gpu,
            [64; 2],
            TextureFormat::Rgba8UnormSrgb,
            &desk,
            looks::style(desk.look),
            false,
        )
        .expect("stage load");
        stage
            .cast
            .features(&stage.renderer.kit(&gpu), true, true)
            .expect("initial features load");
        assert!(!stage.patient);

        report.features.coats = true;
        report.features.undergrowth = true;
        report.features.occlusion = true;
        let mesh = oxel_ground::Mesh::default();
        let sky = oxel_ground_render::Skylight {
            day: None,
            clouds: Default::default(),
            pace: 1.,
            blows: Vec::new(),
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: Location::ZERO,
            time: 0.,
        };
        let lately = oxel_ground::sky::Lately::default();
        let sea = oxel_ground::wind_sea::WindSea::new(0., 0., 320., 9.81);
        let camera = oxel_ground_render::camera::Orbit::chase(pose);

        let draw_once = |stage: &mut Stage,
                         desk: &Desk,
                         report: &Report,
                         size: [u32; 2],
                         upscale: oxel_ground_render::Upscale| {
            let target = oxel_ground_render::offscreen(&gpu.device, size);
            let view = target.create_view(&Default::default());
            let mut commands = gpu.device.create_command_encoder(&Default::default());
            let lens = camera.lens(mesh.anchor, size, 0.);
            let mut settings = oxel_ground_render::Settings::default();
            settings.picture.upscale = upscale;
            let scene = Scene {
                lens: &lens,
                mesh: &mesh,
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
                settings,
            };
            stage
                .draw(
                    &gpu,
                    &mut commands,
                    &view,
                    desk,
                    Picture {
                        report,
                        crafts: &crafts,
                        woods: None,
                        tree_coats: &[],
                        things: None,
                        pose,
                        scene,
                        sky: sky.clone(),
                        lately: &lately,
                        sea: (&sea, Flow::default()),
                    },
                )
                .expect("stage draw");
        };

        // Loading is over: watch every draw-thread pipeline build from here on.
        let watch = Gpu::watch_pipelines_on_thread();

        draw_once(
            &mut stage,
            &desk,
            &report,
            [64; 2],
            oxel_ground_render::Upscale::Quality,
        );
        // Disable then re-enable coats and undergrowth: re-enabling compiles off-thread.
        report.features.coats = false;
        report.features.undergrowth = false;
        draw_once(
            &mut stage,
            &desk,
            &report,
            [64; 2],
            oxel_ground_render::Upscale::Off,
        );
        assert!(stage.cast.layers.is_none() && stage.cast.carpet.is_none());

        report.features.coats = true;
        report.features.undergrowth = true;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while stage.cast.layers.is_none() || stage.cast.carpet.is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for off-thread coats/undergrowth"
            );
            draw_once(
                &mut stage,
                &desk,
                &report,
                [64; 2],
                oxel_ground_render::Upscale::Off,
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        // Switch look off-thread, then reset epoch and resize.
        desk.look = 1 % looks::LOOKS.len();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while stage.look != desk.look {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for off-thread look switch"
            );
            draw_once(
                &mut stage,
                &desk,
                &report,
                [64; 2],
                oxel_ground_render::Upscale::Off,
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        report.epoch += 1;
        draw_once(
            &mut stage,
            &desk,
            &report,
            [96, 48],
            oxel_ground_render::Upscale::Quality,
        );
        stage.rest();

        let built = watch.into_builds();
        assert!(
            built.is_empty(),
            "Stage::draw built pipelines on the draw thread after load: {built:#?}"
        );
    }

    /// A pickup moving at 10 m/s before a standing camera gives the motion
    /// geometry predicts, within 0.1 pixel, while the ground around it stays still.
    #[test]
    fn truck_moving_at_10_m_s_gives_geometric_motion() {
        moving_actor(false, false, None);
        moving_actor(false, true, None);
        moving_actor(false, false, Some(&things::kinds::ROCK_A));
    }

    #[test]
    fn a_broken_sign_plate_follows_the_last_drawing_of_the_whole() {
        moving_actor(false, false, Some(&things::kinds::PARKING_SIGN));
    }

    #[test]
    fn another_pickup_has_its_own_motion() {
        moving_actor(true, false, None);
    }

    fn moving_actor(guest: bool, walker: bool, prop: Option<&'static things::Kind>) {
        use oxel_ground::{Column, Domain, Mesh};
        use oxel_ground_render::{Settings, camera::Orbit, motion_known, offscreen};

        let gpu = Gpu::new(&Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let size = [480, 270];
        let mut renderer = Renderer::new(
            &gpu,
            size,
            TextureFormat::Rgba8Unorm,
            Style::natural(),
            oxel_ground_render::Sun::default(),
            Some(truck::ACCESS),
        )
        .unwrap();
        let mut truck = Truck::new(&gpu).unwrap();
        truck.restyle(&renderer.kit(&gpu)).unwrap();
        let mut visitor = guest.then(|| truck.another(&gpu));

        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            height: 0.,
            soil: [0., 0.5, 0., 0.],
            ..Column::default()
        });
        let bodies = oxel_bodies::Bodies::join(&mut world);
        let mut mesh = Mesh::default();
        let camera = Orbit {
            target: Location::new(0., 1.1, 0.),
            yaw: 0.,
            pitch: 0.18,
            range: 9.,
            following: false,
            align: false,
            ..Orbit::default()
        };
        world.mesh(camera.target, 1800., 2, &mut mesh);
        let lens = camera.lens(mesh.anchor, size, 0.);

        let pose_at = |x: f64| {
            let mut pose = TruckPose {
                position: Location::new(x, 0.88, 0.),
                orientation: [0., 0., 0., 1.],
                ..TruckPose::default()
            };
            let offsets = [
                [-0.84, 0.44, 1.32],
                [0.84, 0.44, 1.32],
                [-0.84, 0.44, -1.32],
                [0.84, 0.44, -1.32],
            ];
            for (w, off) in pose.wheels.iter_mut().zip(offsets) {
                w.position = Location::new(x + off[0], off[1], off[2]);
                w.orientation = [0., 0., 0., 1.];
                w.radius = 0.44;
                w.grounded = false;
            }
            pose
        };

        let target = offscreen(&gpu.device, size);
        let view = target.create_view(&Default::default());
        let settings = Settings {
            targets: true,
            ..Settings::default()
        };
        let step = 10.0 / 60.0;

        let mut person = Figure::new(&gpu).unwrap();
        person.restyle(&renderer.kit(&gpu)).unwrap();
        let mut props = Props::default();
        let mut seen = if let Some(kind) = prop {
            props.restyle(&renderer.kit(&gpu)).unwrap();
            let scale = if kind.frame.is_some() {
                1.
            } else {
                1. / kind.body().wide
            };
            let thing = things::Thing::new(kind, [0.; 2], 0.).scaled(scale);
            Some(things::Things::lay(&world, &bodies, &[thing]).seen())
        } else {
            None
        };
        let mut old = None;
        for x in [0.0, step] {
            if let Some(seen) = &mut seen {
                let start = &seen.stood[0];
                seen.moved = [things::Moved {
                    which: 0,
                    at: start.at.translated([
                        if start.kind.is_framed() { 2. * x } else { x },
                        0.,
                        0.,
                    ]),
                    turn: start.turn,
                    bed: start.bed,
                }]
                .into();
                if x > 0.
                    && let Some(built) = start.kind.built()
                {
                    // The whole already moved this tick. The detached plate
                    // must read its pose from the last picture instead.
                    let plate = built.frame.members[1];
                    let span = built.spans[1];
                    let mut rod = things::Rod::new(plate.stuff, plate.section, span[1] - span[0]);
                    rod.span = span;
                    seen.apart = [things::Piece {
                        which: 0,
                        member: 1,
                        slot: things::Slot::fixed(1),
                        rod: rod.into(),
                        at: start.at.translated([x, 0., 0.]),
                        turn: start.turn,
                        water: None,
                    }]
                    .into();
                }
                props.show(&gpu, Some(seen), 0., true);
            }
            let mut look = Look::new(
                oxel_walker::Person::new(Location::new(x, 0., 0.), 0.)
                    .shown()
                    .pose(),
            );
            look.key = 1;
            person.show(&[look]);
            // The local truck stays still. A visitor must have its own history.
            if visitor.is_some() {
                truck.update(truck::State {
                    pose: pose_at(0.),
                    brake: true,
                    paint: [0.5; 3],
                    laden: 0.,
                    whole: true,
                });
            }
            let shown = visitor.as_mut().unwrap_or(&mut truck);
            shown.update(truck::State {
                pose: pose_at(x),
                brake: false,
                paint: [0.6, 0.15, 0.12],
                laden: 0.,
                whole: true,
            });
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            renderer.draw(
                &gpu,
                &mut cmd,
                &view,
                Scene {
                    mesh: &mesh,
                    particles: &[],
                    imprints: None,
                    foam: &[],
                    swell: None,
                    wakes: &[],
                    churns: &[],
                    flames: &[],
                    globe: None,
                    lens: &lens,
                    settings,
                },
                if prop.is_some() {
                    &mut props
                } else if walker {
                    &mut person
                } else {
                    shown
                },
            );
            gpu.queue.submit([cmd.finish()]);
            if x == 0. {
                old = Some(gpu.screenshot(&target).unwrap());
            }
        }

        let old = old.unwrap();
        let image = gpu.screenshot(&target).unwrap();
        let mut matched = 0;
        let snap = renderer.targets().expect("targets should exist");
        let motion_raw = gpu.read_pixels(snap.motion).unwrap();
        let depth_raw = gpu.read_pixels(snap.depth).unwrap();
        let motion = bytemuck::cast_slice::<u8, [f32; 2]>(&motion_raw);
        let depth = bytemuck::cast_slice::<u8, f32>(&depth_raw);
        let inv = lens.view_proj_f64.inverse();
        let (mut truck_px, mut max_truck_err, mut max_truck_mag, mut max_ground_err) =
            (0usize, 0.0_f64, 0.0_f64, 0.0_f64);
        for y in 2..size[1] - 2 {
            for x in 2..size[0] - 2 {
                let idx = (y * size[0] + x) as usize;
                let z = depth[idx];
                if z <= 1e-4 {
                    continue;
                }
                let ndc_x = (f64::from(x) + 0.5) / f64::from(size[0]) * 2. - 1.;
                let ndc_y = 1. - (f64::from(y) + 0.5) / f64::from(size[1]) * 2.;
                let w = inv * glam::DVec4::new(ndc_x, ndc_y, f64::from(z), 1.);
                let p = w.truncate() / w.w;
                let got = motion[idx];
                assert!(motion_known(got), "unknown motion at ({x},{y})");
                if p.y > 0.1 {
                    let prev_clip = lens.view_proj_f64 * (p - DVec3::new(step, 0., 0.)).extend(1.);
                    let prev_ndc = prev_clip.truncate() / prev_clip.w;
                    let prev_px = glam::DVec2::new(
                        (prev_ndc.x * 0.5 + 0.5) * f64::from(size[0]),
                        (-prev_ndc.y * 0.5 + 0.5) * f64::from(size[1]),
                    );
                    let expected =
                        glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5) - prev_px;
                    let err = (glam::DVec2::new(f64::from(got[0]), f64::from(got[1])) - expected)
                        .length();
                    max_truck_err = max_truck_err.max(err);
                    max_truck_mag = max_truck_mag.max(expected.length());
                    let q = (glam::vec2(x as f32, y as f32) - glam::Vec2::from(got))
                        .round()
                        .as_uvec2();
                    let now = image.get_pixel(x, y);
                    matched += usize::from(old.get_pixel_checked(q.x, q.y).is_some_and(|was| {
                        (0..3)
                            .map(|i| u32::from(now[i].abs_diff(was[i])))
                            .sum::<u32>()
                            < 90
                    }));
                    truck_px += 1;
                } else if p.x.abs() > 2.5 || p.z.abs() > 3.0 {
                    let err = glam::DVec2::new(f64::from(got[0]), f64::from(got[1])).length();
                    max_ground_err = max_ground_err.max(err);
                }
            }
        }
        assert!(
            matched * 2 > truck_px,
            "{matched}/{truck_px} reprojected colours, walker {walker}"
        );
        assert!(
            truck_px > if walker || prop.is_some() { 200 } else { 4000 },
            "only {truck_px} moving pixels, walker {walker}"
        );
        assert!(
            max_truck_mag > 5.,
            "pickup motion too small: {max_truck_mag:.3} px"
        );
        assert!(
            max_truck_err < 0.1,
            "10 m/s pickup motion error {max_truck_err:.4} px (motion {max_truck_mag:.2} px)"
        );
        assert!(
            max_ground_err < 0.01,
            "standing ground error {max_ground_err:.4} px"
        );
    }
    /// Shapes take room on the graphics card and time before a wood is whole. There were 692 of
    /// them once, most of a gigabyte.
    #[test]
    fn a_whole_wood_shares_few_shapes() {
        use oxel_ground::CELL;
        use oxel_ground_render::Picture;
        use oxel_plants::{
            forest::looks,
            grove::{Lush, SIDE},
        };
        use oxel_scene_render::plants::class::{Class, Levels};
        use std::collections::HashSet;

        for map in ["lake", "snow", "divide"] {
            let map_entry = crate::maps::find(map).unwrap();
            let plan = (map_entry.woods)(&map_entry.sites[0]).unwrap();
            let grove = plan.grove(Lush::default());
            let far = (Picture::default().woods.far / (SIDE as f64 * CELL)).ceil() as i128;
            let tiles = (-far..=far).flat_map(|x| (-far..=far).map(move |z| [x, z]));
            let (mut stems, mut classes) = (0, HashSet::new());
            for stem in tiles.flat_map(|tile| grove.stand(tile)) {
                stems += 1;
                classes.insert(Class::of(&stem.tree, looks(stem.seed), false));
            }
            let levels = classes.iter().flat_map(|c| {
                [Levels::Finest, Levels::Most]
                    .into_iter()
                    .flat_map(|levels| c.draw(levels).levels)
            });
            // As `Crowd` packs them.
            let bytes: usize = levels
                .map(|l| 44 * l.corners.len() + 4 * l.indices.len())
                .sum();
            let (shapes, megabytes) = (classes.len(), bytes / 1_000_000);
            println!("{stems} trees on {map} have {shapes} shapes of {megabytes} MB");
            assert!(stems > 5000 && shapes < 400 && megabytes < 256);
        }
    }

    /// Adding graded stones on top of dense Divide and Lake meadows must stay safely
    /// under `FLOOR_ROOM` (262144) picked plants at 5120x1440 quality 2.
    #[test]
    #[ignore = "5120x1440 GPU FLOOR_ROOM probe; run explicitly with --ignored"]
    fn floor_picked_stays_within_room_on_divide_and_lake() {
        use oxel_ground::Mesh;
        use oxel_ground_render::{Actors, camera::Orbit};
        use std::time::{Duration, Instant};
        use wgpu::{BufferDescriptor, BufferUsages, MapMode, PollType};

        const FLOOR_ROOM: u32 = 262_144;
        let gpu = Gpu::new(&Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let size = [5120, 1440];
        let target = oxel_ground_render::offscreen(&gpu.device, size);
        let view = target.create_view(&Default::default());
        let read = gpu.device.create_buffer(&BufferDescriptor {
            label: Some("floor picked readback"),
            size: 16,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        for (map_key, site_key, views) in [
            (
                "divide",
                "route",
                &[([0., -4.], 0.0_f64), ([0., 50.], 0.25)][..],
            ),
            (
                "lake",
                "slip",
                &[([-5., -45.], 0.0_f64), ([-12., -35.], 0.4)][..],
            ),
        ] {
            let opts = Options::parse_from([
                "test",
                "--map",
                map_key,
                "--site",
                site_key,
                "--quality",
                "2",
            ]);
            let site = opts.site().unwrap();
            let mut field = Field::new(opts.map, site, 42, opts.craft);
            field.command(vec![drives(0.)]);
            field.step(1. / 60.);
            let mut report = field.state();
            let crafts = report.crafts.clone();
            let mut desk = Desk::new(&opts, site, &crafts[0]);
            report.features.undergrowth = true;
            report.features.occlusion = false;
            let mut stage = Stage::in_style(
                &gpu,
                size,
                TextureFormat::Rgba8Unorm,
                &desk,
                looks::style(desk.look),
                false,
            )
            .expect("stage");
            stage.patient = true;
            stage
                .cast
                .features(&stage.renderer.kit(&gpu), false, true)
                .expect("undergrowth features");
            let sky = oxel_ground_render::Skylight {
                day: None,
                clouds: Default::default(),
                pace: 1.,
                blows: Vec::new(),
                changes: None,
                habit: Default::default(),
                look: Default::default(),
                snow: 0.,
                shroud: None,
                eye: Location::ZERO,
                time: 0.,
            };
            let lately = oxel_ground::sky::Lately::default();
            let sea = oxel_ground::wind_sea::WindSea::new(0., 0., 320., 9.81);
            let mut mesh = Mesh::default();
            let mut peak = 0u32;
            for &([x, z], yaw) in views {
                let ground_y = field.world.sample(Location::new(x, 0., z)).height;
                let target_loc = Location::new(x, ground_y + 1.8, z);
                let pose = TruckPose {
                    position: target_loc,
                    orientation: [0., 0., 0., 1.],
                    ..TruckPose::default()
                };
                field.world.mesh(target_loc, 900., 2, &mut mesh);
                let camera = Orbit {
                    target: target_loc,
                    yaw,
                    pitch: 0.14,
                    range: 5.5,
                    following: false,
                    align: false,
                    ..Orbit::default()
                };
                let lens = camera.lens(mesh.anchor, size, 0.);
                desk.camera = camera;
                // Draw once to stream tiles around this view, wait, then draw & readback.
                for step in 0..2 {
                    if step == 1
                        && let Some(carpet) = stage.cast.carpet.as_mut()
                    {
                        carpet.stand(Instant::now() + Duration::from_secs(15));
                    }
                    let settings = oxel_ground_render::Settings {
                        picture: *desk.picture,
                        ..Default::default()
                    };
                    let scene = Scene {
                        lens: &lens,
                        mesh: &mesh,
                        particles: &[],
                        imprints: None,
                        foam: &[],
                        swell: None,
                        wakes: &[],
                        churns: &[],
                        flames: &[],
                        globe: None,
                        settings,
                    };
                    let mut commands = gpu.device.create_command_encoder(&Default::default());
                    stage
                        .draw(
                            &gpu,
                            &mut commands,
                            &view,
                            &desk,
                            Picture {
                                report: &report,
                                crafts: &crafts,
                                woods: report.woods.as_ref(),
                                tree_coats: &[],
                                things: None,
                                pose,
                                scene,
                                sky: sky.clone(),
                                lately: &lately,
                                sea: (&sea, Flow::default()),
                            },
                        )
                        .expect("stage draw");
                    if step == 1 {
                        let counts_buf = stage
                            .cast
                            .carpet
                            .as_ref()
                            .and_then(|c| Actors::picked_totals(&c.floor))
                            .expect("floor picked_totals buffer");
                        commands.copy_buffer_to_buffer(counts_buf, 0, &read, 0, 16);
                    }
                    gpu.queue.submit([commands.finish()]);
                }
                let slice = read.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                let _ = gpu.device.poll(PollType::wait_indefinitely());
                rx.recv().unwrap().unwrap();
                let mapped = slice.get_mapped_range().expect("mapped floor counts");
                let words: [u32; 4] = *bytemuck::from_bytes(&mapped);
                drop(mapped);
                read.unmap();
                let [all, eye, _eye_tris, shadow] = words;
                println!(
                    "{map_key} at [{x:.1}, {:.2}, {z:.1}] (yaw {yaw:.2}): picked={all}/{FLOOR_ROOM} ({:.1}%, eye={eye}, shadow={shadow})",
                    ground_y + 1.8,
                    100. * f64::from(all) / f64::from(FLOOR_ROOM)
                );
                peak = peak.max(all);
                assert!(
                    all < FLOOR_ROOM,
                    "{map_key} picked {all} plants >= FLOOR_ROOM ({FLOOR_ROOM})"
                );
            }
            stage.rest();
            assert!(peak > 0, "{map_key} picked 0 plants");
        }
    }
}
