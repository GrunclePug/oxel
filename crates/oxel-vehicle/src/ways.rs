//! How somebody rides on two wheels: what their hands, trunk and feet do, and when. A machine
//! in a save does not bring these along, so that they can change between two versions.
use oxel_systems::{params, params::unit};

params! {
    /// How a rider goes about it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Ways {
        /// Both hands on the bars.
        pub bars: Bars = Bars::default(), "bars";
        /// The hand on the throttle and the fingers on the levers.
        pub hand: Hand = Hand::default(), "throttle and brakes";
        /// Where they move their weight.
        pub trunk: Trunk = Trunk::default(), "trunk";
        /// Boots on the ground.
        pub feet: Feet = Feet::default(), "feet";
        /// Up on the pegs before a ledge.
        pub ledge: Ledge = Ledge::default(), "ledges";
        /// How they sit.
        pub seat: Seat = Seat::default(), "in the saddle";
        /// What tears them off.
        pub thrown: Thrown = Thrown::default(), "thrown off";
    }
}
params! {
    /// Steering and balance with the bars.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Bars {
        /// Share of the steering lock with which they plan the tightest bend.
        pub locks: f64 = 0.8, "tightest bend" [0.2..=1., unit::PERCENT, 0.05];
        /// How far ahead they look at the pull of the engine as they drive out of a bend.
        pub foresees: f64 = 0.32, "foresees the pull" [0.0..=1., "s", 0.02];
        /// They count on this much friction at the least.
        pub least: f64 = 0.05, "least friction" [0.01..=0.3, "", 0.01];
        /// Share of their usual reserve on ground that gives way.
        pub soft: f64 = 0.52, "reserve on loose ground" [0.1..=1., unit::PERCENT, 0.02];
        /// How fast they let it roll at a stand.
        pub rolls: f64 = 0.96, "rolls" [0.1..=4., "rad/s", 0.02];
        /// How much faster with each m/s.
        pub rolls_more: f64 = 0.14, "rolls faster with speed" [0.0..=0.5, "rad/m", 0.01];
        /// The fastest roll.
        pub rolls_most: f64 = 2.65, "fastest roll" [0.5..=6., "rad/s", 0.05];
        /// How far the front wheel goes out to the other side to begin a lean.
        pub press: f64 = 0.06, "counter-steers" [0.0..=0.3, unit::DEGREE, 0.005];
        /// How much more of that near the speed below which they balance with their feet.
        pub presses: f64 = 2.4, "counter-steers more when slow" [0.0..=6., "", 0.1];
        /// Up to this many times that speed.
        pub until: f64 = 2.25, "slow up to" [1.0..=5., "", 0.05];
        /// Share of the fall by its own weight that they let happen.
        pub drops: f64 = 0.85, "lets it fall in" [0.1..=1.5, unit::PERCENT, 0.05];
        /// How eagerly they go to the lean that they want.
        pub eager: f64 = 1.28, "eagerness" [0.2..=3., "", 0.02];
        /// Slip angles that mobilise the three measured side forces of loose soil, one on
        /// top of the other, rad.
        pub shears: [f64; 3] = [0.07, 0.08, 0.15];
        /// Share of the speed of balance from which on they no longer point the wheel.
        pub points: f64 = 0.62, "points the wheel below" [0.1..=1.9, unit::PERCENT, 0.02];
        /// How late they go over from pointing the wheel to pressing the bar.
        pub late: f64 = 1.6, "goes over late" [0.5..=4., "", 0.1];
    }
}
params! {
    /// The throttle and the brakes.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Hand {
        /// Share of the grip on loose ground that they use for the drive in a bend.
        pub bends: f64 = 0.66, "drive in a loose bend" [0.1..=1., unit::PERCENT, 0.02];
        /// How much more spin than on a road they allow off it.
        pub spins: f64 = 1.5, "spin off the road" [1.0..=4., "", 0.1];
        /// Share of a full spin at which they begin to close at the latest.
        pub closes: f64 = 0.9, "closes before a full spin" [0.5..=1., unit::PERCENT, 0.01];
        /// How much more spin than on a road they allow on ground that gives way.
        pub digs: f64 = 2.1, "spin on loose ground" [1.0..=5., "", 0.1];
        /// Share of a full spin at which they begin to close there at the latest.
        pub dug: f64 = 0.85, "closes before digging in" [0.3..=1., unit::PERCENT, 0.01];
        /// How much sooner they begin to close there in a bend.
        pub sooner: f64 = 0.81, "closes sooner in a bend" [0.0..=0.95, unit::PERCENT, 0.01];
        /// How much sooner they have closed there in a bend.
        pub closed: f64 = 0.57, "closed sooner in a bend" [0.0..=0.95, unit::PERCENT, 0.01];
        /// Share of the pull they count on from which they try more.
        pub more: f64 = 0.6, "tries more from" [0.0..=1., unit::PERCENT, 0.05];
        /// Share of the throttle that is left where the wheels are in the air all the time.
        pub floor: f64 = 0.2, "least throttle on bumps" [0.0..=1., unit::PERCENT, 0.05];
        /// How much a lean that the ground does not hold counts beside the lean itself, for
        /// the brakes.
        pub tips: f64 = 0.6, "brakes less as it tips" [0.0..=2., "", 0.05];
        /// How much a second of the present roll counts.
        pub rolls: f64 = 0.35, "brakes less as it rolls" [0.0..=2., "s", 0.05];
        /// Share of the lean of full care at which the brakes only get what the bend leaves.
        pub cares: f64 = 0.8, "careful with the brakes from" [0.1..=2., unit::PERCENT, 0.05];
        /// Share of the speed of balance below which they brake as hard as they like.
        pub free: f64 = 0.4, "brakes freely below" [0.05..=1., unit::PERCENT, 0.05];
    }
}
params! {
    /// Where the weight of the upper body goes.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Trunk {
        /// How far into the bend, seen from the frame.
        pub into: f64 = 0.14, "into the bend" [-0.5..=0.5, "", 0.01];
        /// How much less of that near a walk, where they lean the machine under them.
        pub under: f64 = 0.22, "leans it under them" [0.0..=0.8, "", 0.01];
        /// How far they stay upright as it leans.
        pub stays: f64 = 0.15, "stays upright" [0.0..=1., "", 0.01];
        /// How far they go against a roll that they did not want.
        pub damps: f64 = 0.45, "against a roll" [0.0..=2., "s", 0.05];
        /// How far to one side at the most.
        pub most: f64 = 0.52, "farthest" [0.0..=1., "", 0.02];
        /// How far they lean towards the balance at a stand.
        pub balances: f64 = 1.4, "balances at a stand" [0.0..=5., "", 0.1];
        /// How much the roll counts there.
        pub settles: f64 = 0.35, "settles at a stand" [0.0..=2., "s", 0.05];
        /// How far uphill they lean across a slope.
        pub uphill: f64 = 1.5, "leans uphill" [0.0..=4., "", 0.1];
        /// How much of a hip that slides off the seat moves their middle.
        pub hips: f64 = 0.32, "goes with the hips" [0.0..=1., unit::PERCENT, 0.02];
        /// From the seat to the middle of the upper body.
        pub high: f64 = 0.22, "arm of the trunk" [0.05..=0.5, unit::CENTIMETRE, 0.01];
        /// How many times the time to straighten up their own swing goes round in.
        pub quick: f64 = 9., "quickness of the trunk" [1.0..=20., "", 0.5];
    }
}
params! {
    /// Boots on the ground, and the stand.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Feet {
        /// How much closer they set a foot downhill.
        pub closer: f64 = 0.28, "closer downhill" [0.0..=1., unit::CENTIMETRE, 0.01];
        /// How much farther back.
        pub behind: f64 = 0.35, "farther back downhill" [0.0..=1., unit::CENTIMETRE, 0.01];
        /// Share of the lean onto the stand from which they let go where its shoe finds
        /// no ground.
        pub lets_go: f64 = 0.9, "steps off at" [0.5..=1., unit::PERCENT, 0.01];
        /// They let go once it rolls no faster.
        pub quiet: f64 = 0.05, "steps off below" [0.005..=0.5, "rad/s", 0.005];
        /// Once the tyres go over the ground no faster.
        pub still: f64 = 0.08, "stands still below" [0.01..=0.5, "m/s", 0.01];
        /// Steepest ground on which they trust the stand, rad.
        pub steep: f64 = 0.451, "parks on slopes up to" [0.05..=0.8, unit::DEGREE, 0.01];
        /// How far they lean a parked one over to its stand at the least, before that takes
        /// the weight.
        pub parks: f64 = 0.16, "leans it on the stand by" [0.02..=0.4, unit::DEGREE, 0.01];
        /// Time to put the stand down or to fold it.
        pub stand: f64 = 0.32, "moves the stand in" [0.05..=2., "s", 0.02];
        /// Time for a step at a stand.
        pub step: f64 = 0.74, "time for a step" [0.3..=2., "s", 0.02];
        /// How much less with each m/s.
        pub hurries: f64 = 0.32, "steps quicker with speed" [0.0..=1., "s²/m", 0.02];
        /// The quickest step.
        pub quickest: f64 = 0.44, "quickest step" [0.2..=1., "s", 0.02];
        /// Share of a step for which the boot bears.
        pub bears: f64 = 0.7, "share on the ground" [0.5..=0.95, unit::PERCENT, 0.01];
        /// How far they set a boot ahead of the hip at least.
        pub ahead: f64 = 0.045, "sets it ahead" [0.0..=0.2, unit::CENTIMETRE, 0.005];
        /// Share of their longest stride that they use.
        pub strides: f64 = 0.88, "longest stride" [0.3..=1., unit::PERCENT, 0.02];
        /// Share of a step in which a boot takes up its load or gives it back.
        pub takes: f64 = 0.07, "takes the load in" [0.01..=0.3, unit::PERCENT, 0.01];
        /// How high they lift a boot for the next step.
        pub lifts: f64 = 0.078, "lifts the boot" [0.01..=0.3, unit::CENTIMETRE, 0.005];
        /// How much closer they set the boots while they walk it, in widths of a boot.
        pub narrow: f64 = 0.75, "walks narrower" [0.0..=2., "", 0.05];
        /// It rolls back when it goes backwards faster than this.
        pub back: f64 = 0.05, "rolls back from" [0.0..=0.5, "m/s", 0.01];
        /// Somebody walks it when at least this much of their weight is on their feet, and
        /// means to turn when they look so far to the side.
        pub means: f64 = 0.05, "smallest intent" [0.0..=0.5, unit::PERCENT, 0.01];
        /// How much of the load of a foot that lifts off the other one takes over at once.
        pub hands_over: f64 = 0.55, "hands the load over" [0.0..=1., unit::PERCENT, 0.05];
        /// How fast an ankle gives to the side before the boot slips along.
        pub ankle: f64 = 0.22, "give of an ankle" [0.0..=1., "m/s", 0.01];
        /// They get up to push once the rear wheel, or the front one at a walk, is so deep.
        pub sunk: f64 = 0.04, "pushes when sunk" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// Or once the wheel turns by so much faster than it goes.
        pub spun: f64 = 0.4, "pushes when it spins" [0.05..=2., unit::PERCENT, 0.05];
        /// While it goes no faster than this.
        pub spun_below: f64 = 0.65, "pushes a spinning one below" [0.0..=2., "m/s", 0.05];
        /// Off the road the tread may slip by this much below half a metre a second.
        pub slipped: f64 = 0.28, "pushes when it slips" [0.0..=2., "m/s", 0.02];
        /// Whoever has this much of their weight on their feet goes on pushing.
        pub goes_on: f64 = 0.45, "goes on pushing from" [0.0..=1., unit::PERCENT, 0.05];
        /// Up to this speed.
        pub on_below: f64 = 0.9, "goes on pushing below" [0.0..=3., "m/s", 0.05];
    }
}
params! {
    /// How they take a ledge or a rock.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Ledge {
        /// Time between two looks at the ground ahead.
        pub looks: f64 = 0.045, "looks every" [0.01..=0.5, "s", 0.005];
        /// They stay in the saddle below this speed.
        pub from: f64 = 1.5, "rises from" [0.0..=5., "m/s", 0.1];
        /// How far ahead they look.
        pub sees: f64 = 0.36, "looks ahead" [0.05..=2., "s", 0.02];
        /// The nearest and the farthest place they look at, m.
        pub between: [f64; 2] = [0.8, 6.];
        /// How close to the wheel a rock counts.
        pub near: f64 = 0.16, "rocks within" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// How high a rock is that counts.
        pub rock: f64 = 0.047, "rises for a rock of" [0.01..=0.3, unit::CENTIMETRE, 0.005];
        /// How uneven the ground is that counts.
        pub bump: f64 = 0.065, "rises for a bump of" [0.01..=0.3, unit::CENTIMETRE, 0.005];
        /// How long they stay up after the rear wheel has passed.
        pub stays: f64 = 0.09, "stays up for" [0.0..=1., "s", 0.01];
        /// How high they rise off the seat.
        pub high: f64 = 0.145, "rises by" [0.0..=0.4, unit::CENTIMETRE, 0.005];
        /// How much their knees give with the fork.
        pub knees: f64 = 0.65, "gives with the fork" [0.0..=2., unit::PERCENT, 0.05];
        /// The most travel of the fork that their knees follow.
        pub follows: f64 = 0.09, "follows the fork for" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How far forward they are over the ledge.
        pub fore: f64 = 0.04, "forward" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How far they move back before it.
        pub aft: f64 = 0.12, "back before it" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// How long the way from back to front takes.
        pub shifts: f64 = 0.2, "shifts within" [0.05..=1., "s", 0.01];
    }
}
params! {
    /// The pose in the saddle, as far as the machine does not say it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Seat {
        /// How far they lean forward at a stand.
        pub stoops: f64 = 0.22, "leans forward" [0.0..=1., unit::DEGREE, 0.02];
        /// How much farther they duck from the wind with each m/s.
        pub ducks: f64 = 0.012, "ducks from the wind" [0.0..=0.05, "rad s/m", 0.001];
        /// They duck no farther beyond this speed.
        pub fast: f64 = 40., "ducks up to" [5.0..=80., unit::KMH, 1.];
        /// How far they follow bars that they turn.
        pub follows: f64 = 0.55, "follows the bars" [0.0..=1.5, unit::PERCENT, 0.05];
        /// How much farther a short one has to lean.
        pub reaches: f64 = 1.6, "a short one leans" [0.0..=4., "", 0.1];
        /// How far the shoulders lead into a bend.
        pub leads: f64 = 0.04, "shoulders lead" [0.0..=0.3, unit::DEGREE, 0.01];
        /// How far they turn with the bars.
        pub turns: f64 = 0.2, "shoulders turn" [0.0..=1., unit::PERCENT, 0.02];
        /// Share of the lean by which they keep their head up.
        pub head: f64 = 0.6, "keeps the head up" [0.0..=1., unit::PERCENT, 0.05];
        /// How far they look into the bend that they want.
        pub looks: f64 = 0.4, "looks ahead into a bend" [0.0..=1.5, unit::DEGREE, 0.05];
        /// How far they look into the one that they are in.
        pub sees: f64 = 0.3, "looks along with a lean" [0.0..=1.5, unit::PERCENT, 0.05];
    }
}
params! {
    /// How hard a blow has to be to tear the hands off the bars.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Thrown {
        /// Time over which a blow adds up: a fork takes it in one stroke.
        pub within: f64 = 0.09, "a blow lasts" [0.01..=0.5, "s", 0.01];
        /// Speed along the ground that the frame may lose in it, or that a grip may be
        /// torn away with.
        pub stops: f64 = 3.6, "holds on to a stop of" [0.5..=20., unit::KMH, 0.1];
        /// Speed down that a landing may take away.
        pub lands: f64 = 5., "holds on to a landing of" [0.5..=20., "m/s", 0.1];
        /// A landing counts only from this speed down.
        pub falls: f64 = 4., "lands from" [0.0..=20., "m/s", 0.1];
        /// They let go of one that slides on its side faster than this.
        pub slides: f64 = 2.8, "lets go of a slide from" [0.0..=20., unit::KMH, 0.1];
        /// It is on its side beyond this lean.
        pub lies: f64 = 0.85, "on its side from" [0.3..=1.5, unit::DEGREE, 0.05];
    }
}
