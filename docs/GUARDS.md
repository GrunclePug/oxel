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
  `six_cylinders_at_3000_rpm_and_four_octaves_lower` guard against
  losing idle detail or changing pitch to add bass.
- `starter_overrun_and_limiter_follow_fuel_without_losing_speed` checks
  the distinction between a moving crank and a firing engine.
