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
  and [Mazda3](https://www.mazdausa.com/siteassets/pdf/owners-optimized/2016/mazda3-4door/2016-mazda3-owners-manual.pdf#page=191)
  as references. The pickup uses the existing brake intervention. Neither
  simulates a manufacturer's complete stability programme.
