# Driving help

In the lab search for `driving help`. The choice travels with the player across
vehicles. A scene can override it like any other player setting. Reset to
`by device` for full with keys and some with the pad. Games send the resolved
choice on `Controls` each tick. Existing callers get full.

* **Off** gives direct pedals and steering. No brake modulation, brake on a
  spinning half-shaft, throttle or clutch trimming, speed steering or correction
  into a slide. The gearbox, differential locks, steering rate and travel still
  apply. A bike still has a rider who balances, walks and steers by leaning.
* **Some** adds the systems fitted below. No system turns the wheel for you.
* **Full** also permits the driver to meter power over loose ground in the
  buggy, six-wheeler and rally car, countersteer in the rally car and manage
  throttle and clutch on the bike. The individual build settings still apply.

Hold B (A and B together on the pad) for the rear brake. Or floor the throttle,
lift and floor it again within 0.4 seconds. Either gives direct control until
released. Space or A alone is the ordinary service brake.

## Steering the motorcycle

Ask for the side you want to go to. The rider looks and leans that way.
At a walk they point the bars into the bend and can put a boot down.
When walking backwards the rear wheel backs towards the requested side
and the front swings out. At speed the rider briefly presses the inside
grip forward to start the roll, then steers under the falling weight.
This is the [press and lean described by the Motorcycle Safety Foundation](https://msf-usa.org/wp-content/uploads/2021/07/Street_Motorcycle_Tips.pdf#page=21).
The front contact can move outwards at first. The rider knows which lean
they asked for, so they do not plant a boot to undo it. In the air the
hands line up the front tyre for landing. Moving the torso exchanges
angular momentum with the machine until the wheels take load again.

With full help the rider also eases out the clutch when the rear wheel
has to spin up the engine. As the bike slows, weight leaves the rear
wheel and the rider can let the clutch transmit less torque. The
[Motorcycle Operator Manual](https://msf-usa.org/wp-content/uploads/2023/02/motorcycle-operator-manual.pdf#page=12)
describes the risk of a rear skid on a hurried shift into a bend.

In a steady turn the angle between vertical and the line from contact to
the centre of mass is `atan(speed² / (gravity × radius))`. A round tyre
rolls onto its shoulder, moving the contact into the bend. The bike
itself must lean farther, as in the [Darmstadt measurements](https://www.ifz.de/IMC/Session8/IMC2020-Session8-IFZ_2020_TUD_Paper_Smartphones_MotorcycleDynamics.pdf#page=2).
The rider estimates the shift with the average radius of the two
crowns. The contact solver still finds each tyre's loaded strip. The
rider feels wheelspin at that strip and reserves part of the grip for
drive or braking. When the surface changes under a bend, a slide can
still put the machine down.

A [bank-angle switch](https://www.veloxracing.com/downloads/manuals/Yamaha-YZF-R1-Service-2002.pdf#page=36)
cuts ignition on a fallen machine. Here the frame must bear on the
ground beyond the fall angle for half a second, an estimated delay.
Picking the bike up resets the switch.

At a stop the rider chooses a foot, slides across the saddle and
reaches down. The [reference bike](https://cdn2.yamaha-motor.eu/prod/product-assets/2023/XTZ700/Factsheets/2023-XTZ700-_en-GB.pdf#page=4)
has an 875 mm saddle. The rig uses the pelvis marker above it and
the same hip, knee and ankle positions as the walker. Adjust
`person/body/height` to change that reach. A short rider needs more
lean and lifts the heel further. Each part of the sole that bears
weight presses its own tread into soft ground. If it slides, the
friction work limits how much loose material it can push ahead.

## What is fitted in Some

* **Rally car** — mechanical only. [FIA Appendix J, article 254A](https://argent.fia.com/web/fia-public.nsf/AA14B02E46310FC5C1257A8A00392E92/%24FILE/254A%20%2812-13%29-%2828.09.2012%29.pdf)
  prohibits electronic driver aids in Super 2000 Rally, explicitly including ABS and ASR.
* **Motorcycle** — the rider works the clutch since the player has no lever.
  The rider feeds in torque up to a share of the static tipping moment, with
  no wheelspin or pitch feedback. A hard launch can still lift the front.
  The only electronic aid is ABS, as on the [2024 Ténéré 700](https://cdn2.yamaha-motor.eu/prod/product-assets/2024/XTZ700/Factsheets/2024-XTZ700_en.pdf).
  Use Off for ABS disabled. The [2025 model](https://cdn2.yamaha-motor.eu/prod/product-assets/2025/XTZ700/Factsheets/2025-XTZ700_en-GB.pdf)
  with traction control is a different generation.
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
