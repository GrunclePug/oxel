//! How somebody rides on two wheels: what their hands, trunk and feet do, and when. A machine
//! in a save does not bring these along, so that they can change between two versions.
use oxel_systems::{params, params::unit};

params! {
    /// How a rider goes about it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Ways {
        /// Both hands on the bars.
        pub bars: Bars = Bars::default(), "bars";
        /// The hand on the throttle.
        pub hand: Hand = Hand::default(), "throttle";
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
        /// They point the wheel into a bend below the first of these speeds, and balance with
        /// it from the second one on, m/s.
        pub balances: [f64; 2] = [0.7, 1.5];
        /// How far they lean against a nose that comes round faster than the bend while the
        /// rear wheel spins, for each rad/s.
        pub picks: f64 = 0.02, "leans against a spin" [0.0..=0.3, "s", 0.01];
        /// And after a tail that hangs out, for each rad.
        pub trails: f64 = 0.01, "leans after a slide" [0.0..=0.5, "", 0.01];
        /// And at the most.
        pub picks_most: f64 = 0.12, "leans for a slide up to" [0.0..=0.4, unit::DEGREE, 0.01];
        /// How far across the way it goes they turn a front wheel that rolls, and one that
        /// brakes with all its grip, rad.
        pub bites: [f64; 2] = [0.45, 0.12];
        /// How much farther at the most they turn a front wheel that brakes.
        pub brakes: f64 = 0.12, "turns farther as it brakes" [0.0..=0.5, unit::DEGREE, 0.02];
        /// A rear wheel that slides by more than this angle, along or aside, no longer leads the
        /// machine, and they lean against the spin.
        pub lets: f64 = 0.2, "rear wheel leads up to" [0.02..=1., unit::DEGREE, 0.02];
        /// How far they let the tail hang out in a bend while the rear wheel spins.
        pub hangs: f64 = 0.25, "hangs the tail out by" [0.0..=0.8, unit::DEGREE, 0.02];
        /// With all of its grip in the pull of the engine they still count on this share of it
        /// to the side.
        pub least_left: f64 = 0.3, "least hold as it pulls" [0.0..=1., unit::PERCENT, 0.05];
        /// Share of its usual load that the front wheel needs for them to steer into a bend.
        pub needs: f64 = 0.3, "front wheel steers from" [0.01..=1., unit::PERCENT, 0.05];
        /// How soon they feel a tread that spins or drags.
        pub feels: f64 = 0.08, "feels a slide in" [0.01..=0.5, "s", 0.01];
        /// How far aside they let a wheel slide that spins or drags. The more, the more of its
        /// grip holds to the side.
        pub slides: f64 = 0.45, "slides up to" [0.05..=1.2, unit::DEGREE, 0.02];
    }
}
params! {
    /// The throttle. It is the player's.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Hand {
        /// How fast a wrist turns it, in whole turns of the grip.
        pub wrist: f64 = 5., "wrist" [1.0..=50., "1/s", 0.5];
        /// They take the next gear by how fast the machine goes, or this many times as fast
        /// while the rear wheel spins.
        pub spins: f64 = 1.3, "shifts up at a spin of" [1.0..=10., "", 0.1];
        /// Share of the grip of the rear wheel that they let a slower crank take.
        pub drags: f64 = 0.5, "lets the clutch drag up to" [0.1..=2., unit::PERCENT, 0.05];
        /// They keep the gear while the machine pitches faster than this.
        pub shakes: f64 = 0.6, "keeps the gear from a pitch of" [0.1..=10., "rad/s", 0.1];
        /// The right foot holds what the engine gives beyond the pull that leaves so much of its
        /// load on the front wheel.
        pub light: f64 = 0.12, "keeps on the front wheel" [0.0..=0.5, unit::PERCENT, 0.01];
        /// And so much more of it in the tightest bend.
        pub bends: f64 = 0.25, "keeps more of it in a bend" [0.0..=0.5, unit::PERCENT, 0.01];
        /// How much harder than for a stop that foot can press.
        pub presses: f64 = 2., "presses the rear brake by" [0.0..=4., unit::PERCENT, 0.05];
        /// How far they pull the front lever at first.
        pub first: f64 = 0.4, "front brake at first" [0.05..=1., unit::PERCENT, 0.05];
        /// The slip of the front tread, over the speed, at which they pull no harder.
        pub skids: f64 = 0.2, "front wheel slips up to" [0.02..=1., unit::PERCENT, 0.01];
        /// How quickly they pull harder.
        pub pulls: f64 = 4., "squeezes the lever" [0.1..=30., "1/s", 0.5];
        /// And how quickly they let go of a wheel that skids.
        pub releases: f64 = 12., "releases the lever" [0.1..=60., "1/s", 0.5];
        /// How quickly that foot, or the hand on the lever, brings the wheel in the air back down.
        pub lowers: f64 = 4., "brings a wheel down" [0.0..=15., "rad/s", 0.5];
    }
}
params! {
    /// Where the weight of the rider goes, and how strong their legs and arms are.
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
        pub settles: f64 = 1., "settles at a stand" [0.0..=2., "s", 0.05];
        /// How hard they throw it over to the foot on which they mean to stand, until that one
        /// bears.
        pub goes: f64 = 0.3, "goes over to a foot with" [0.0..=1., "", 0.05];
        /// How far uphill they lean across a slope.
        pub uphill: f64 = 1.5, "leans uphill" [0.0..=4., "", 0.1];
        /// How much of a hip that slides off the seat moves their middle.
        pub hips: f64 = 0.32, "goes with the hips" [0.0..=1., unit::PERCENT, 0.02];
        /// From the seat to the middle of the upper body.
        pub high: f64 = 0.22, "arm of the trunk" [0.05..=0.5, unit::CENTIMETRE, 0.01];
        /// How quickly they lean to one side.
        pub quick: f64 = 11., "quickness of the trunk" [1.0..=30., "rad/s", 0.5];
        /// The pull at full throttle in first gear that they expect.
        pub expects: f64 = 11., "expects a pull of" [0.0..=20., "m/s²", 0.5];
        /// How soon they brace themselves for a steady push of the machine.
        pub braces: f64 = 0.15, "braces within" [0.02..=1., "s", 0.01];
        /// How stiff they keep their knees. Soft ones let the machine come up under them.
        pub knees: f64 = 7., "stiffness of the knees" [1.0..=30., "rad/s", 0.5];
        /// And their arms, along the machine.
        pub elbows: f64 = 8., "stiffness of the arms" [1.0..=30., "rad/s", 0.5];
        /// How well both damp that.
        pub damped: f64 = 0.8, "damping of knees and arms" [0.1..=2., unit::PERCENT, 0.05];
        /// What both legs bear at the most.
        pub legs: f64 = 3200., "strength of both legs" [500.0..=8000., "N", 100.];
        /// How hard knees and hands pull them down to a machine that drops away.
        pub pulls: f64 = 500., "holds on with" [0.0..=2000., "N", 50.];
        /// What their arms and knees hold along it.
        pub arms: f64 = 1300., "strength of both arms" [100.0..=4000., "N", 50.];
        /// How far their legs lift them off the saddle until they are straight.
        pub tall: f64 = 0.5, "stands up to" [0.1..=0.8, unit::CENTIMETRE, 0.01];
        /// How far ahead and back their arms let them go.
        pub reaches: f64 = 0.5, "reaches" [0.1..=0.8, unit::CENTIMETRE, 0.01];
        /// The jerk at the end of that which their hands can still hold. Shoulders and back give
        /// way by 0.1 m, over which the strength of both arms stops them from this speed.
        pub grips: f64 = 1.8, "holds on to a jerk of" [0.1..=10., "m/s", 0.1];
        /// How hard they can run up against the tank and stay on.
        pub tank: f64 = 3., "stays on behind the tank up to" [0.1..=10., "m/s", 0.1];
        /// Share of its load that they try to keep on either wheel as it pulls or brakes.
        pub keeps: f64 = 0.3, "keeps on the light wheel" [0.0..=0.9, unit::PERCENT, 0.05];
        /// How far over the bars they get.
        pub over: f64 = 0.38, "over the bars" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// And how far back.
        pub behind: f64 = 0.26, "behind the saddle" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// The trunk alone brings their weight so far ahead. After that the hips have to go.
        pub folds: f64 = 0.1, "folds ahead by" [0.0..=0.25, unit::CENTIMETRE, 0.01];
        /// With each rad of a trunk that folds.
        pub bends: f64 = 0.19, "weight ahead as the trunk folds" [0.05..=0.4, "m/rad", 0.01];
        /// How much they rise as their hips go ahead over the tank.
        pub clears: f64 = 0.6, "rises over the tank" [0.0..=2., "", 0.05];
        /// How far back they hang from a nose that drops in the air.
        pub drops: f64 = 0.6, "hangs back from a drop" [0.0..=2., "m/rad", 0.05];
        /// How far ahead they lean there for each m/s by which the rear wheel races.
        pub lands: f64 = 0.01, "leans into a landing under power" [0.0..=0.1, "s", 0.005];
        /// How far ahead they are while they heave it out of a hole.
        pub heaves: f64 = 0.24, "ahead to heave" [0.0..=0.5, unit::CENTIMETRE, 0.01];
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
        /// Steering that means a bend: the inside foot goes out for it, and at a stop they
        /// change to the foot of that side.
        pub turns: f64 = 0.3, "foot out for a bend from" [0.05..=1., unit::PERCENT, 0.05];
        /// A foot that is out stays out up to this many times the speed up to which it goes out.
        pub until: f64 = 1.35, "foot out until" [1.0..=3., "", 0.05];
        /// How far ahead they feel it go over when they put out a foot against that.
        pub feels: f64 = 0.2, "feels a fall ahead by" [0.0..=1., "s", 0.02];
        /// Time from the peg to the ground for a foot that has no hurry, and for one that has to
        /// catch a fall, s.
        pub reaches: [f64; 2] = [0.25, 0.14];
        /// The inside foot also goes out for a rear wheel that slides aside this fast.
        pub slides: f64 = 1., "foot out for a slide of" [0.1..=5., "m/s", 0.1];
        /// Up to this speed.
        pub fast: f64 = 12., "foot out in slides up to" [1.0..=30., unit::KMH, 0.5];
        /// How far past the lean at which a foot comes out they let it go before they change to
        /// the other one.
        pub over: f64 = 3., "changes feet at" [1.0..=5., "", 0.1];
        /// Leaning so much further than they mean to at a stop, they set the foot as far out as
        /// ever. Before that they set it closer.
        pub props: f64 = 0.15, "foot far out at" [0.05..=1., unit::DEGREE, 0.01];
        /// What a leg bears whose boot slides along the ground.
        pub dabs: f64 = 1600., "strength of a leg on the move" [0.0..=5000., "N", 50.];
        /// How stiff it is then, over the leg of a machine that stands. A hard kick takes the
        /// load off the tyres, and they slide away.
        pub eases: f64 = 0.5, "soft leg on the move" [0.1..=1., unit::PERCENT, 0.05];
        /// How far ahead of the peg the boot skims along in a slow bend.
        pub skims: f64 = 0.16, "skims ahead by" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// They stand on the foot that is nearer to the ground if it is by this much lean.
        pub level: f64 = 0.02, "stands on the nearer foot by" [0.0..=0.3, unit::DEGREE, 0.005];
        /// A foot that needs a lean of more than this is out of reach, if the other is not.
        pub farthest: f64 = 0.08, "leans for a foot up to" [0.05..=0.5, unit::DEGREE, 0.01];
        /// A boot stays where it stands while the machine goes no faster than this.
        pub stays: f64 = 0.12, "stands below" [0.01..=1., "m/s", 0.01];
        /// Until it has moved on by this much and half a boot.
        pub gives: f64 = 0.03, "sets it anew after" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How far ahead of the hip, from the first of these to the second, a boot goes that
        /// pushes the machine back, m.
        pub backs: [f64; 2] = [-0.24, 0.33];
        /// How far behind it, one after the other, both boots go that heave it ahead, m.
        pub heaves: [f64; 2] = [0.2, 0.5];
        /// Time for a boot to the next foothold on the way back, where the other leg pushes
        /// meanwhile.
        pub swings: f64 = 0.8, "steps back in" [0.1..=2., "s", 0.02];
        /// And to set both of them for a push out of a hole.
        pub sets: f64 = 0.42, "sets a boot to heave in" [0.1..=2., "s", 0.02];
        /// Share of the way after which a boot on its way comes down at once, where the machine
        /// falls to that side.
        pub stabs: f64 = 0.3, "stabs it down from" [0.0..=1., unit::PERCENT, 0.05];
        /// How high they lift a boot for the next step.
        pub lifts: f64 = 0.078, "lifts the boot" [0.01..=0.3, unit::CENTIMETRE, 0.005];
        /// How high over the ground it waits for its turn.
        pub waits: f64 = 0.012, "holds the boot ready at" [0.0..=0.1, unit::CENTIMETRE, 0.001];
        /// What of their weight is on their boots while they walk it back.
        pub bears: f64 = 1., "stands on the boots with" [0.0..=1., unit::PERCENT, 0.05];
        /// A boot that bears no more than this goes on to its next foothold.
        pub light: f64 = 40., "lifts a boot below" [0.0..=300., "N", 5.];
        /// Both boots come out at a start while the rear wheel slips along so fast.
        pub spins: f64 = 3., "both feet out from a wheelspin of" [0.5..=30., "m/s", 0.5];
        /// How far they rock over to the boot that was set last.
        pub rocks: f64 = 0.045, "rocks by" [0.0..=0.2, unit::DEGREE, 0.005];
        /// Share of the way across the saddle that their hips go with it.
        pub sways: f64 = 0.5, "sways by" [0.0..=1., unit::PERCENT, 0.05];
        /// How long a leg takes to push with all it has.
        pub builds: f64 = 0.24, "builds up the push in" [0.02..=1., "s", 0.02];
        /// How long they can heave with both legs before they set them anew.
        pub longest: f64 = 1.2, "heaves for up to" [0.2..=4., "s", 0.1];
        /// How much of the machine they lift by the bars as they heave.
        pub hauls: f64 = 350., "hauls at the bars with" [0.0..=1000., "N", 10.];
        /// How high they get off the saddle for it.
        pub off: f64 = 0.25, "off the saddle by" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// A push that gained less than this was in vain.
        pub gains: f64 = 0.02, "in vain below" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// After so many of those they stop and think of something else, until the throttle
        /// has been closed.
        pub gives_up: f64 = 10., "gives up after" [1.0..=50., "times", 1.];
        /// How much closer they set the boots while they walk it, in widths of a boot.
        pub narrow: f64 = 0.75, "walks narrower" [0.0..=2., "", 0.05];
        /// It rolls back when it goes backwards faster than this.
        pub back: f64 = 0.05, "rolls back from" [0.0..=0.5, "m/s", 0.01];
        /// A throttle that is open by less than this is closed.
        pub means: f64 = 0.05, "smallest throttle" [0.0..=0.5, unit::PERCENT, 0.01];
        /// How fast an ankle gives to the side before the boot slips along.
        pub ankle: f64 = 0.22, "give of an ankle" [0.0..=1., "m/s", 0.01];
        /// They also get up to push once the rear wheel has spun so far for nothing.
        pub spun: f64 = 8., "heaves after a spin of" [1.0..=100., "m", 1.];
        /// They get up to push once a wheel sits in a hole that is so deep.
        pub sunk: f64 = 0.06, "heaves from a hole of" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How far before and behind a wheel they look for the rim of its hole, in radii.
        pub rims: f64 = 1.4, "looks for the rim at" [1.0..=3., "", 0.1];
        /// While it goes no faster than this.
        pub on_below: f64 = 0.9, "heaves below" [0.0..=3., "m/s", 0.05];
    }
}
params! {
    /// How they take a ledge or a rock.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Ledge {
        /// Distance between two places that they look at.
        pub steps: f64 = 0.3, "looks every" [0.1..=1., unit::CENTIMETRE, 0.05];
        /// They stay in the saddle below this speed.
        pub from: f64 = 1.5, "rises from" [0.0..=5., "m/s", 0.1];
        /// How far ahead they look.
        pub sees: f64 = 0.8, "looks ahead" [0.05..=3., "s", 0.05];
        /// The nearest and the farthest place they look at, m.
        pub between: [f64; 2] = [1., 14.];
        /// How close to the wheel a rock counts.
        pub near: f64 = 0.1, "rocks within" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// How high a rock is that counts.
        pub rock: f64 = 0.03, "rises for a rock of" [0.01..=0.3, unit::CENTIMETRE, 0.005];
        /// How uneven the ground is that counts.
        pub bump: f64 = 0.03, "rises for a bump of" [0.01..=0.3, unit::CENTIMETRE, 0.005];
        /// How long they stay up after the rear wheel has passed.
        pub stays: f64 = 0.25, "stays up for" [0.0..=2., "s", 0.05];
        /// They are on their legs as well where the lower wheel comes down from so high.
        pub drop: f64 = 0.08, "rises for a drop of" [0.0..=0.5, unit::CENTIMETRE, 0.01];
        /// How high they rise off the seat.
        pub high: f64 = 0.26, "rises by" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// How far forward they are once the front wheel is over it.
        pub fore: f64 = 0.1, "forward" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How far they move back before it.
        pub aft: f64 = 0.08, "back before it" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// A rear wheel climbs by itself at speed, and throws the tail up. They stay back until
        /// it is over: not at all at the first of these speeds, and fully at the second, m/s.
        pub climbs: [f64; 2] = [3., 7.];
        /// How far back.
        pub hangs: f64 = 0.2, "hangs back at speed" [0.0..=0.5, unit::CENTIMETRE, 0.01];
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
    /// When they come off, other than by a jerk that their hands cannot hold.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Thrown {
        /// They let go of one that slides on its side faster than this.
        pub slides: f64 = 2.8, "lets go of a slide from" [0.0..=20., unit::KMH, 0.1];
        /// It is on its side beyond this lean.
        pub lies: f64 = 1.1, "on its side from" [0.3..=1.5, unit::DEGREE, 0.05];
    }
}
