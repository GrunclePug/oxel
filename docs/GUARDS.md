# Engine sound checks

[Listening tests](../crates/oxel-machine-sound/tests/listen.rs) use the
[truck recordings and measurement windows](../crates/oxel-machine-sound/engines/README.md#truck-comparisons).

- `pickup_keeps_the_low_orders_and_the_open_air_detail` checks the 7 m
  rear view at 4300, 4800 and 5250 rpm. Between 25% and 70% of power
  must fall below 200 Hz. The power centroid must stay between 200 and
  610 Hz and the 2–4 kHz band between −24 and −12 dB relative to total.
- `cruising_in_the_pickup_cab_keeps_the_firing_note_and_overtones`
  checks the filtered cab at 1350 rpm and 18% load. The centroid must
  be 145–290 Hz, the share below 200 Hz 25–78%, and power above 2 kHz
  between −35 and −23 dB.
- `idle_has_overtones_and_load_keeps_detail_without_hiss` and
  `pickup_banks_at_3000_rpm_and_four_octaves_lower` guard against
  losing idle detail or changing crank speed to add bass. At 3000 rpm
  the firing rate stays at 150 Hz while the strongest note is 75 Hz.
- `pickup_pulses_vary_between_two_turns_of_the_crank` compares successive
  40 ms cycles at 3000 rpm. The energy of the difference divided by
  the sum of the two energies must stay between 0.10 and 0.90. A loop
  of identical pulses gives zero and uncorrelated noise approaches one.
- `starter_overrun_and_limiter_follow_fuel_without_losing_speed` checks
  the distinction between a moving crank and a firing engine.
