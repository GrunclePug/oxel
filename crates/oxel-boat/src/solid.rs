//! Hull geometry for the common contact solver. A change of load moves
//! the centre of mass, not the point where the rail meets a post.
use crate::{Boat, designs::FIRST, shapes::Workboat, vessel::Vessel};
use glam::{DQuat, DVec3, dvec3};
use oxel_ground::systems::{
    Body,
    pieces::{Meets, Piece, Pieces, Shape as Form},
};

/// Radius of the rubber rubbing strake, m. The same rail meets other bodies.
pub const FENDER_RADIUS: f64 = 0.062;

/// Centre of the rubber on the port sheer, in hull axes.
pub fn fender(lines: &Workboat, z: f64) -> DVec3 {
    let [x, y] = lines.section(z).side[2];
    dvec3(x + 0.035, y - 0.05, z)
}

/// One cache per hull, shared by neither saves nor different boats.
pub struct Hull {
    fit: u64,
    centre: DVec3,
    pieces: [Pieces; 2],
}

impl Hull {
    pub fn new(boat: &Boat) -> Self {
        Self {
            fit: boat.fit(),
            centre: boat.vessel.centre,
            pieces: contacts(boat),
        }
    }
    pub fn solid(&mut self, boat: &Boat) -> (Body, Pieces) {
        if self.fit != boat.fit() || self.centre != boat.vessel.centre {
            *self = Self::new(boat);
        }
        let (pose, own) = (boat.pose(), boat.body());
        let body = Body {
            at: pose.at,
            turn: pose.turn.to_array(),
            twist: own.twist(),
            mobility: own.mobility(),
            free: [0.; 6],
        };
        (body, self.pieces[usize::from(boat.can_cruise())].clone())
    }
}

/// Both versions carry people, bump other bodies and meet trunks. The
/// second lets distant spray fall straight back into the lake.
fn contacts(boat: &Boat) -> [Pieces; 2] {
    let Some(s) = boat.skiff() else {
        return launch_contacts(&boat.vessel);
    };
    let centre = boat.vessel.centre;
    let lines = s.lines();
    let well = &boat.vessel.wells[0];
    let mut pieces = vec![];
    let mut block = |a: DVec3, b: DVec3| {
        pieces.push(Piece::block([a, b].map(|p| (p - centre).to_array())));
    };
    // Short blocks follow the taper and leave the open well clear.
    let dz = lines.length / 12.;
    for i in 0..12 {
        let z = f64::from(i) * dz;
        let section = lines.section(z + 0.5 * dz);
        let [x, y] = section.side[2];
        let floor = well.floor.max(section.side[1][1] + 0.015);
        block(
            DVec3::new(-x, section.side[0][1], z),
            DVec3::new(x, floor, z + dz),
        );
        for side in [-1., 1.] {
            let mid = side * (x - 0.025);
            block(
                DVec3::new(mid - 0.025, floor, z),
                DVec3::new(mid + 0.025, y, z + dz),
            );
        }
    }
    let stern = lines.section(0.).side[2][0];
    block(
        DVec3::new(-stern, well.floor, 0.),
        DVec3::new(stern, lines.depth, 0.05),
    );
    for &[z, y] in s.seats() {
        let half = lines.section(z).side[1][0];
        block(
            DVec3::new(-half, y - 0.04, z - 0.12),
            DVec3::new(half, y, z + 0.12),
        );
    }
    let all = Pieces::new(pieces);
    [all.clone(), all]
}

fn launch_contacts(boat: &Vessel) -> [Pieces; 2] {
    let all = solid(boat);
    let distant = Pieces::new(all.iter().cloned().map(|mut p| {
        p.meets.grains = false;
        p
    }));
    [all, distant]
}

/// What `look` shows of it, between two corners each, from the keel at the transom: the
/// open deck between its sides, the wheelhouse, and the bow with the ramp folded up.
fn solid(boat: &Vessel) -> Pieces {
    let centre = boat.centre;
    let place = |cm: [i32; 3]| 0.01 * DVec3::from(cm.map(f64::from)) - centre;
    let block = |ends: [DVec3; 2]| Piece::block(ends.map(|end| end.to_array()));
    // In whole centimetres.
    let mut open: Vec<_> = [
        [[-140, 10, 0], [140, 46, 780]],
        [[-140, 46, 0], [140, 115, 9]],
        [[-78, 46, 55], [78, 229, 195]],
        [[-110, 50, 898], [110, 150, 950]],
        // The bottom under the bow, so that nothing gets stuck there.
        [[-110, 30, 780], [110, 50, 898]],
        // The sides, which come closer towards the bow.
        [[141, 30, 0], [152, 115, 780]],
        [[-152, 30, 0], [-141, 115, 780]],
        [[128, 50, 780], [139, 115, 920]],
        [[-139, 50, 780], [-128, 115, 920]],
    ]
    .map(|ends| ends.map(place))
    .into();
    // The engines, with the bracket that carries them.
    for d in &boat.drives {
        let pin = d.pivot - centre;
        let (low, high) = (place([-24, 5, -55]), place([24, 80, 0]));
        open.push([low, high].map(|end| pin + (end + centre) * d.size));
        let mut arm = [place([-30, 16, 0]), place([30, 66, 0])];
        arm.iter_mut().for_each(|end| end.x += d.pivot.x);
        arm[0].z = pin.z;
        open.push(arm);
    }
    // There the deck climbs with the bottom, from 46 to 88 cm over two metres.
    let climbs = Piece::new(Form::cuboid([1.2, 0.15, 1.]))
        .at((DVec3::new(0., 0.523, 8.057) - centre).to_array())
        .turned(DQuat::from_rotation_x(-0.212).to_array());
    // A trunk stays outside of it all.
    let closed = [
        [[-140, 10, 0], [140, 115, 780]],
        [[-100, 50, 780], [100, 135, 950]],
        [[-78, 115, 55], [78, 229, 195]],
    ];
    // The painted side steps in towards the bow. A square corner there can
    // catch a timber on the quay. The rubber outside it is one smooth rail.
    let rails = [-1., 1.].into_iter().flat_map(|side| {
        let at = move |z| {
            let p = fender(&FIRST, z);
            DVec3::new(side * p.x, p.y, p.z) - centre
        };
        let bow = FIRST.length;
        let ends = [
            0.,
            FIRST.shoulder * bow,
            0.82 * bow,
            0.94 * bow,
            0.98 * bow,
            bow,
        ];
        (1..ends.len()).map(move |i| {
            let (a, b) = (at(ends[i - 1]), at(ends[i]));
            Piece::new(Form::Capsule {
                radius: FENDER_RADIUS,
                half: 0.5 * a.distance(b),
            })
            .turned(DQuat::from_rotation_arc(DVec3::Y, (b - a).normalize()).to_array())
            .at(((a + b) * 0.5).to_array())
            .meets(Meets::BODIES)
        })
    });
    let open = open
        .into_iter()
        .map(block)
        .chain([climbs])
        .map(|p| p.meets(Meets::BODIES.and(Meets::GRAINS)));
    let closed = closed.map(|ends| block(ends.map(place)).meets(Meets::TRUNKS));
    Pieces::new(open.chain(closed).chain(rails))
}
