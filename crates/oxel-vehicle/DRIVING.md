# Driving help

In the lab search for `driving help`. The choice travels with the player across
vehicles. A scene can override it like any other player setting. Reset to
`by device` for full with keys and some with the pad. Games send the resolved
choice on `Controls` each tick. Existing callers get full. The motorcycle has one rider across all inputs.

* **Off** gives direct pedals and steering. No brake modulation, brake on a
  spinning half-shaft, throttle or clutch trimming, speed steering or correction
  into a slide. The gearbox, differential locks, steering rate and travel still
  apply.
* **Some** adds the systems fitted below. No system turns the wheel for you.
* **Full** also permits the driver to meter power over loose ground in the
  buggy, six-wheeler and rally car and countersteer in the rally car.
  The individual build settings still apply.

Hold B (A and B together on the pad) for the rear brake. Or floor the throttle,
lift and floor it again within 0.4 seconds. On four or more wheels either
gives direct control until released. Space or A alone is the ordinary service brake.

## Steering the motorcycle

Ask for the side you want to go to. The rider looks and leans that way.
In a bend at up to about 16 km/h the inside boot goes out ahead of the peg
and skims over the ground, as riders on loose ground do. It pushes the bike back up when it tips
further than the bend holds, also while both wheels slide. When walking
backwards the rear wheel backs towards the requested side
and the front swings out. At speed the rider briefly presses the inside
grip forward to start the roll, then steers under the falling weight.
This is the [press and lean described by the Motorcycle Safety Foundation](https://msf-usa.org/wp-content/uploads/2021/07/Street_Motorcycle_Tips.pdf#page=21).
The front contact can move outwards at first. The rider knows which lean
they asked for, so they do not plant a boot to undo it. In the air the
hands line up the front tyre for landing. Moving the torso exchanges
angular momentum with the machine until the wheels take load again.

The player's throttle reaches the machine in full on the same step,
even during a wheelie or a slide. The brake acts on the same step.
Straight on, the rider takes all the lever. In a bend they keep
enough grip to steer and squeeze harder as the bike comes upright.
A request to walk back stops a forward roll first. With a boot
planted and the throttle closed, the rider holds the lever at a
standstill and releases it at the first request for gas. In a shift
the clutch opens and the throttle stays where the player holds it.
The clutch can limit what a slower crank takes from the rear wheel
without limiting its pull.
B controls the rear brake. The bike has ABS as on the
[2024 Ténéré 700](https://cdn2.yamaha-motor.eu/prod/product-assets/2024/XTZ700/Factsheets/2024-XTZ700_en.pdf).
Its 204 kg wet mass, 689 cm³ twin, 54 kW at 9,000 rpm and suspension travel
follow the [manufacturer's data](https://cdn2.yamaha-motor.eu/prod/product-assets/2021/XTZ700/Factsheets/2021-XTZ700_en-GB.pdf).
The [service manual](https://www.orbsurfer.com/pdfs/Yamaha%20Tenere700_2020-sm.pdf#page=28)
gives both reductions and all six ratios. Compare the start with the
[5.1 s run to 100 km/h](https://www.insella.it/prova/yamaha-tenere-700-2019).
The [rear-wheel dynamometer trace](https://www.cycleworld.com/bikes/yamaha-tenere-700-dyno-test-2023/)
includes driveline loss. Torque in the engine model is at the crank.

In a steady turn the angle between vertical and the line from contact to
the centre of mass is `atan(speed² / (gravity × radius))`. A round tyre
rolls onto its shoulder, moving the contact into the bend. The bike
itself must lean farther, as in the [Darmstadt measurements](https://www.ifz.de/IMC/Session8/IMC2020-Session8-IFZ_2020_TUD_Paper_Smartphones_MotorcycleDynamics.pdf#page=2).
The rider estimates the shift with the average radius of the two
crowns. The contact solver still finds each tyre's loaded strip. A wheel
that spins or drags has less grip left to hold to the side, and the rider
leans as far as the rest of it allows and steers after the slide. They
remember what the soil held, so a stone or a hop does not change their mind.
When the surface changes under a bend, a slide can still put the
machine down.

### How the rider catches a lean

Take left as positive. Let φ be the lean of the combined mass, p its
rate, M the mass, h its height and c the crown radius. At a stop the
two tyres stay put. Gravity has moment Kφ with K = Mg(h − c) for
small angles. With roll inertia I about the mass centre and a correcting
moment B from a boot, the parallel-axis rule gives

    (I + Mh²) p′ = Kφ − B
    T = √((I + Mh²)/K),  d = φ + Tp,  T d′ = d − B/K.

Without a boot, d grows by a factor of e in time T. A foot that takes
τ to land can catch at most |d| = exp(−τ/T) Bmax/K. That is why the
boot comes off its peg early. With B = 2Kd the same error decays at
the rate it grew. Divide the moment by the distance out to the sole.
Only the boot on that side can push, where it reaches, as hard as the
leg and the ground allow.

Once rolling, the contact line moves. Write v and y for forward and
side speed, r for yaw rate, δ for front wheel course and a, b for the
distances to the wheels. With trail t, turning the fork sweeps the
front contact backwards across the turn. The speeds across the treads
are y − hp + ar − vδ − tδ′ and y − hp − br to first order. A spinning
wheel has little side force to spare. The force turns with slip, so its
side stiffness per m/s is about the force divided by the slip speed.
The rider measures that response and the load on each wheel. In soil
a lug shears one patch along the whole slip vector. At slip speed d
with sideways component w, only the fraction w/d of that shear acts
across the bike. Solve for w on the measured shear curve.

The two side forces F and G give M(y′ + vr) = F + G. They also give
yaw moment aF − bG and roll moment −h(F + G). Include trail, drive,
wheel spin and the drag of a sliding boot. Solve for the tyre forces
in a steady turn. A rear impulse j changes y by j/M and r by −bj/J
for yaw inertia J. The part free to roll also changes p by −hj/I.
At each end compare the side force left under the current load to
the full grip at the mean load. The lesser fraction is how much of
the contact line both tyres can hold. A boot can support part of
the rest. For a free fraction f, rear drift changes by
(1/M + b²/J + f h²/I) j. Multiply this mobility by rear side stiffness
to get the drift decay rate. Aim the fork along the remaining slide.

When the rear spins, ask what change of yaw rate the front alone
can give. An impulse there changing r by Δr also changes rear drift
by (J/(aM) − b) Δr. Holding that rate, rear drift then changes at
((a + b)G − D)/(aM) − vr for drive moment D. Predict it one T ahead,
allowing G to oppose the slide. Leave steering lock to follow that
drift. Solve aF = bG + JΔr/T − D for the front thrust and balance
h(F + G) plus wheel precession against gravity and trail to get the
lean. Blend into this turn as the spin grows relative to road speed.

With pull X each tyre under load N can supply at most
√((μN)² − X²) to the side. Changing up with a faster crank puts
extra angular impulse Jₑ Δω through the new ratio. Count its share
of X over the gear change. Allow for the bend just requested at the
grips even before the rear tyre takes a side load. Keep this gear
if losing that force for the shift would take the yaw rate outside
tolerance, provided there are still revs to spare.

Limit entry to a roll rate that can still
be arrested, p² ≤ 2α |Δφ| at available deceleration α. On exit it
is the front tyre that has to act first. An extra force F there
initially rolls the bike at hF/I rad/s² and changes transverse speed
at the patch by (1/M + h²/I + a²/J) F per second. The hands must
be able to follow that change of course.

The grip can disappear before a planned lean changes. With a leg in
reach, move the plan with critical damping over one fall time. Ask
the boot for the share of the lean the tyres cannot hold. Of the
support available now, some will be gone in a fall time. While the
fork is light and the inside boot can still bear, keep that fraction
of the bank already reached, up to what the turn calls for. This
saves a last hard push that would unload the driven tyre.

When setting off, limit the fork angle by v² |tan δ| ≤ (a + b)g |tan φ|.
Use at least the lean that takes a boot off its peg. Allow for the
speed the bike can reach while the hands unwind the bars.
Count the pull already felt over the full swing. Before the clutch
bites, count the expected pull only over the swing just asked for.
Take the larger speed gain. Measure the fork's course along the grade
and across it. Projecting the axle onto the horizontal adds a false
turn of −atan(sin α tan φ) with straight bars on a grade α at bank φ.
With pitch α uphill, the bearing changes at r + p tan α. Turn
the lateral axis through (r + p tan α)T
and project the ground normal onto it. Leave grip for the steeper
cross-slope if the bike will turn downhill. Correcting a yaw error Δr
at the front in time T takes another JΔr/(aT) of side force, so allow
the leg for its roll moment too.

Under hard braking, a radian of steering changes front side force by
roughly k v + X, with side stiffness k and signed pull X. As the wheel
locks those terms can cancel. Bring in the trunk in proportion to that
loss. A shift x follows x″ + 2ωx′ + ω²x = ω²u up to the limits of
strength and travel. Include its reaction on roll and yaw. To use the
same five equations, match the response at the free roll growth rate
s = √(K/I), where x/u = ω²/(s + ω)².

At each step the rider minimizes the squared errors in φ, p, y, r and
δ, plus the cost of steering rate, boot moment and trunk shift. Each is
in units of its working range. Integrate the linear equations at the
midpoint of each half fall time and complete the square backwards over
six fall times. Use just the first correction. If the bars reach a
stop, minimize that same quadratic along the stop to find how much
the leg can take over. Until the sole reaches the ground the hands
make up as much of the missing effort as they can. Torque at the grips
must overcome the trail and spin of the front wheel. Both the fork and
the trunk exchange momentum with the frame. All loads still go through the
ordinary contact and joint solvers.

In flight, turning the spinning front wheel trades roll and yaw
momentum with the frame. Estimate the time to the ground from the
lower tyre's clearance and the vertical speed of the mass centre.
Try a constant steering rate in each half of that flight. The final
bank, roll rate, yaw rate and both sideways patch speeds depend
linearly on these two rates to first order. Minimize those five
errors and the two efforts, then ask the hands for the first rate.

A dip between crests takes away the front force for an instant.
For weight W, steady rear drive satisfies X ≤ μ(W − Nf) and
(a + b) Nf = bW − hX. Estimate drive D as the greater of the expected pull
in this gear and the force at the current axle torque, plus
Iᵣ max(0, ω − v/R)/(R τ). The extra term is the angular momentum
stored above rolling speed released in one bar movement τ.
With u = max(0, b − μh), even maximum traction at the rear
leaves Wu/(a + u) in steady pitch. Count as extra
support only the part of (bW − hD)/(a + b) left after
reserving |Yf|/μf for the steady side force in the bend.
Aim for the larger of the two estimates, never more than the
load just felt. Allow for lift and any grip taken by braking.

On landing, both tyre loads can rise faster than the rider feels them.
In steady pitch the front load would be (bN − hX)/(a + b), with drive X
and total normal load N. Use at least the weight for N. When both tyres
take the impact, compare their current loads and the drive at the same
instant. A jolt that triples all three still leaves the same fraction
of the steering available.

On yielding ground, turning the front tyre through a small angle α
changes the side force by (k v + X) α. Until the hands can unwind it,
that force turns the bike. Limit its impulse to the yaw error still
available times J/a plus I |d|/(h T) for catching the roll. Use this
limit in proportion to the square of the share of rear slip along
the wheel at the largest drift the rider allows. Count only the spin
still present out of that felt over the last swing.

For a wheelie let z and u be the distances ahead of and above the rear
hub to the mass centre and W the weight normal to the ground. With
shaft torque t and rear pull X the rising moment is D = t + uX − Wz.
Its slope per radian is S = Xz + Wu. With pitch inertia J including
Mz² and pitch rate q, the same growing part is D + q√(JS).
The rider folds low over the tank first. If the drive in this gear
can unload the front even then, bring the roll rate down in time T.
Keep the inside boot carrying a slow right turn while it can still
help and the front is down. Only with the right boot on its peg,
the rear tyre on the ground and the front rising in the air can they
press the rear pedal. Allow for every centimetre the
hips can still move forward and the change in drive as the clutch
locks. Solve for just enough pedal torque to return to the boundary,
up to what the brake can give. Release as soon as the nose drops.

### Stops and falls

The rider takes the lever in a bend, or steers into one on the brakes.
A kick from a rut during a straight stop leaves the lever alone. For a
bend use the bank φ above the resting balance and the roll rate p.
The wheels must be able to catch φ + T p. Let y be g times the tangent
of its angle of pull. With L = a + b and yaw rate r, reserve side
forces per unit mass of (b |y| + J |r|/(M T))/L at the front and
(a |y| + J |r|/(M T))/L at the back. This leaves room to unwind the
yaw in a fall time whichever tyre has to do it.

For brake forces Bf and Br at full lever, again per unit mass, a
fraction u transfers u D = u h (Bf + Br)/L to the front. At each tyre
use the largest u from zero that still fits the grip, including the
side force Y above. Take μ from the share of grip used for steering.
At the front use √((Bf u)² + Y²) ≤ μ (g b/L + u D).
At the rear use Br and g a/L − u D. Take the smaller of the two
limits. Keeping the front rolling leaves k v + X of side force
per radian of steering. As the bike comes upright or the boots take
over, squeeze all the way.

A [bank-angle switch](https://www.veloxracing.com/downloads/manuals/Yamaha-YZF-R1-Service-2002.pdf#page=36)
cuts ignition on a fallen machine. Here the frame must bear on the
ground beyond the fall angle for half a second, an estimated delay.
Picking the bike up resets the switch.

At a stop the rider picks a foot, slides across the saddle, reaches down and
leans onto it by about three degrees. That boot stays where it is and the
other one on its peg. They only change sides when a push throws them over,
when they steer that way or when the ground there is out of reach. The
[reference bike](https://cdn2.yamaha-motor.eu/prod/product-assets/2023/XTZ700/Factsheets/2023-XTZ700-_en-GB.pdf#page=4)
has an 875 mm saddle. The rig uses the pelvis marker above it and
the same hip, knee and ankle positions as the walker. Adjust
`person/body/height` to change that reach. A short rider needs more
lean and lifts the heel further. Each part of the sole that bears
weight presses its own tread into soft ground. If it slides, the
friction work limits how much loose material it can push ahead.

The rider sees rough ground about a second ahead and
[rises on the pegs](https://itd.idaho.gov/wp-content/uploads/2025/03/motorcycle_manual.pdf#page=62)
until both wheels are over it. At a walk they move ahead to help the rear wheel up. Faster
than that it climbs by itself and throws the tail up. A clutch impulse
could lift the front early where the grip μ lets the rear take the
whole weight and still pull hard enough, μh ≥ b. Keep the gear there.
On a short lip they rise with the fork, on a longer one they bend their
knees and let the machine come up. For an extra push N at the rear the
most nose-up moment available is N(μh − b), so on slippery ground they
save that stroke for the landing.

In the air they hang back as far as the nose drops. So their arms
have a way to go when the front wheel lands first. Knees and elbows are springs with limits: up
to 3200 N in both legs, 500 N to pull themselves down, 1300 N along the
machine. What they cannot hold goes into the motion of the body, until the
legs are straight or the arms are stretched. A jerk there of more than
1.8 m/s takes the bars out of their hands. Forwards the tank stops them, up to 3 m/s and less
the more the machine stands on its nose. Nothing else throws them, except
a slide on the side of the machine.
To back up they first stop on both brakes. They stay in the saddle with a part of their weight on their
boots. One boot stands and its leg pushes the machine back, while the other
goes to its next foothold. The machine rocks over to that, and the first boot
comes off the ground once nothing presses on it. In a hole that a wheel has dug
they get off the saddle and lean over the bars, plant both boots beside the
rear of the engine and heave with both legs while the player keeps the
throttle open. That takes their weight off the rear wheel's sinkage and adds
up to 900 N along the ground. Ten pushes in a row that gain nothing end it, until the
throttle has been closed.
A slow stop and a normal dismount give the rider time to put down the
stand. Its steel shoe has to find ground that can take the load.

Press **E** to get off. A rider at rest waits for the stand. After a
fall, step to the lower side. Face the machine and press **F** to take
the grip and the rail beside the saddle. The walker bends down to lift
a dropped bike, then walks with it. **W** and **S** push it forwards and
backwards, and **A** and **D** turn the bars. Stop and press **F** to
lower the stand and let go. Letting go in motion leaves it unsupported.

The hand force acts halfway between the two grips, with a reaction
through the walker's feet. Its moment about the line of tyre contact
has to overcome the weight of the tilted machine. Reach, leg strength
and the friction at the boots limit the lift. The hands cannot help
someone who is already falling or swimming.

A jerk that their hands cannot hold or a low-side at speed throws the rider. The host
uses the same fitted hips, hands and feet as the picture. The pelvis
carries its incoming velocity, including rotation of the frame. The
frame keeps the remaining momentum.
See [rider motion under braking and impact](https://saemobilus.sae.org/articles/motorcycle-rider-trajectory-pitch-brake-applications-impacts-2008-01-0164).

The skid plate, pegs, bars and engine guards have different bearing
areas. The same contact that slows the slide delivers pressure and work
to the bed. The work limits the soil pushed ahead of the machine.

For direction changes, compare the [instrumented lane changes, figure 47](https://doi.org/10.34726/hss.2021.54766)
with peak rates of about 20–80°/s and the
[roll rate recorded on a track](https://www.datamc.org/data-acquisition/gps-data-analysis/roll-rate/).
Racing transitions can approach 200°/s. A tall trail bike needs room to
catch the roll with the remaining grip. Dry-road grip is below the
[peak measured on pavement](https://www.trl.co.uk/uploads/trl/documents/PPR496.pdf#page=8).
The [surface table](https://rosap.ntl.bts.gov/view/dot/88343/dot_88343_DS1.pdf#page=200)
gives 0.60 for gravel and 0.68 for dry dirt. These are estimates on
uniform surfaces. [Wet mud can supply as little as 0.1–0.3](https://www.mdpi.com/2071-1050/15/8/6945).
A soft bed supplies its own strength and shear response. The rider
estimates the attainable force from the loaded strip and steers for
the slip angle it needs. The tyres still have to develop that force.

## What is fitted in Some

* **Rally car** — mechanical only. [FIA Appendix J, article 254A](https://argent.fia.com/web/fia-public.nsf/AA14B02E46310FC5C1257A8A00392E92/%24FILE/254A%20%2812-13%29-%2828.09.2012%29.pdf)
  prohibits electronic driver aids in Super 2000 Rally, explicitly including ABS and ASR.
* **Buggy** — we specify a mechanically braked home-built rail. [VW buggy steering brakes](https://www.chirco.com/dune-buggy-and-baja-bug-vw-parts/dune-buggy-brakes-pedals-and-parts/dune-buggy-cutting-brakes-parts/)
  are an example of the driver applying a brake directly. A Subaru engine
  alone does not supply wheel sensors or a brake modulator.
* **Six-wheeler** — we chose manual locks like the [Pinzgauer 712, operator's manual, pp. 56–58](https://sd652bdd95dd972a2.jimcontent.com/download/version/1651420138/module/11677102572/name/Steyr-Puch%20Pinzgauer%20710%20712%20Trucks%20Operator%27s%20Manual%20PDF.pdf#page=56).
  The fictional build borrows an engine and gearbox from a van. Neither it
  nor the buggy has a unique production specification.
* **Pickup and sedan** — ABS and traction control, using the [Silverado](https://www.chevrolet.com/ownercenter/content/dam/gmownercenter/gmna/dynamic/manuals/2018/Chevrolet/Silverado/2018-chevrolet-silverado-owners-manual.pdf#page=277)
  and a 2016 compact four-door
  as references. The pickup uses the existing brake intervention. Neither
  simulates a manufacturer's complete stability programme.

## Water and the automatic gearbox

A [Hilux](https://mag.toyota.co.uk/hilux-wading-water/) has a published
wading depth of 700 mm. A [standard Ranger](https://www.fromtheroad.ford.com/content/dam/fordmediasite/eur/en/library/2026/ready-set-ford-ranger-super-duty/2026_Ford_Ranger_Super_Duty_spec_sheet_EUR.pdf)
is rated for 800 mm. These are reference operating depths. Waves, pitch
and the height of the air inlet all matter.

On the model the left headlamp lens sits 0.22–0.31 m above the body origin.
The lower lip of the inlet behind it stands about 0.93 m over level ground.
We estimate a 70 × 60 mm opening, a discharge coefficient of 0.62 and a
0.45 litre pocket below the filter. Water flows in under the head over the
wet part of the opening. When the pocket fills, ignition cuts out. Once the
inlet clears it takes two seconds to drain a full pocket. The starter then
tries again. This models a blocked air supply and assumes no internal damage.
**R** looks for nearby dry ground. Moving the truck preserves the water
already in the box.

When a spinning tyre catches, a locked torque converter releases below its
lock speed, even during a shift. With power requested the box can then drop
several gears. The pickup, sedan and six-wheeler all request earlier shifts
on keys with full help. A full trigger can still request the late upshift.
