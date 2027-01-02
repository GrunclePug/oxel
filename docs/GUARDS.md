# Engine sound checks

[Lab listening tests](../games/lab/src/sound/tests/listening.rs) use the same
world snapshot, propagation paths and mixer as a live game.

- `no_vehicle_screens_its_own_engine_or_tyres` casts all five rays at
  72 bearings around each of the six chassis, both parked and moving.
  Other vehicles, trailers and walls must still obstruct sound.
- `circling_an_engine_keeps_the_exhaust_a_little_stronger` and
  `circling_the_boats_keeps_the_outboards_at_the_stern` compare the same
  firing cycles at 12 bearings, 3, 7 and 20 m away, at two heights. The pipe
  side must be strongest, with at most 3 dB variation around the vehicle and
  less than 0.8 dB between neighbours. All eight also check the shadow of a
  trailer and a wall at 72 bearings, with and without the emitting body.
- `tyres_reach_the_far_ear_and_obey_a_screen` checks a vehicle directly
  to one side, then repeats the run behind an obstacle.
- Set `OXEL_LISTEN` to an existing directory and run the ignored
  `a_slow_orbit_and_a_turn_in_the_wind` for a continuous orbit, open and
  screened comparisons, the lake boat trailer and a full turn in a crosswind.

[Listening tests](../crates/oxel-machine-sound/tests/listen.rs) use the
[truck recordings and measurement windows](../crates/oxel-machine-sound/engines/README.md#truck-comparisons).

- `recorded_pull_keeps_air_at_seven_metres` bounds the live 3000 rpm centroid, low orders and treble against the outdoor truck pass.
- `recorded_pickup_follows_the_crank_through_start_and_stop` checks starter, firing, slowing compressions and silence.
- `a_parked_pickup_finishes_stopping_and_starting_its_engine` runs the
  actual pickup on the ground at 30, 60 and 144 Hz. Key-off must stop the
  crank before the vehicle sleeps. On restart it must fire and let go of the
  starter. The parked vehicle must reach sleep again in both cases.
- `lifting_off_keeps_the_recorded_burble_until_idle` compares the quietest 50 ms and the largest step between neighbours with the Caprice recording. Test a free rev and a release from standing load, sliding the windows one sample at a time.
- `the_two_recorded_ranges_are_sorted_and_never_repeat_a_grain` checks the microphone bank and transitions at both RPM limits.
- The following V6 spectral and pitch references exercise the simulated pickup. The cycle variation and allocation tests exercise the live recordings.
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

# Vehicle coats

- `oxel-lab` → `a_walker_parks_a_motorcycle_on_a_slope_or_lets_it_lie_down` picks a motorcycle up on six slopes and parks it. Either the stand bears it or it lies there, and nobody holds it for ever.
- `oxel-ground` → `who_comes_back_first_leaves_the_place_of_the_other` lets a wall and a body that the world has put away share a cell. The wall comes back first, and the place of the other stays free of water.
- `oxel-lab` → `the_pickup_sheds_its_load_on_firm_ground` drives the pickup for 100 m in Grounds mud and 200 m on a sealed road. It weighs the body, arches, underside and wheels, checks the 15–50 kg range, and checks that most of the wet soil and dry minerals come off by 150 m and stay off at 200 m. It balances each mineral against the field, airborne material and road.
- `oxel-coat` → `a_side_dries_by_its_water_its_air_and_its_sun` times how long a film takes on each side of a painted block. Half the water takes about half as long. At 50 km/h the front and the sides dry alike and much sooner than at rest, and the back in the lee takes longer. The sun shortens it only where it shines.
- `oxel-coat` → `a_film_stays_longer_behind_a_ledge_in_the_same_patch` drives a flat top with a ledge on it through the air. When most of the film ahead of the ledge is gone, most of it behind the ledge is still there, in the same patch.
- `oxel-coat` → `a_side_that_turns_into_the_sun_warms_from_then_on` leaves a dusty side in the shade for half an hour and turns it into the sun. Water that falls on it five seconds later dries as slowly as on a cold side. It was hot at once.
- `oxel-coat` → `a_sleeping_coat_notices_that_it_turned_in_the_sun` turns a dusty block that sleeps by five degrees. It wakes in the sun and sleeps on without one. `a_tile_knows_the_ways_of_each_of_its_places` checks that a patch gets as much air as its best place, and not what all of them get together.
- `oxel-coat` → `repeated_impacts_leave_a_finite_cake_of_mud` weighs all the mud and water on a repeatedly hit door and in the rejected splashes. `wet_clods_come_off_by_distance_and_leave_a_smear` compares two speeds and 30, 60 and 144 Hz against a parked panel, counting every unit shed.
- `oxel-coat` → `a_submerged_wheel_washes_clean_and_sleeps_until_it_surfaces` checks four revolutions at 30, 60 and 144 Hz, no tile scans or runoff while immersed, a new deposit and a bank at one shoulder. `oxel-lab` → `the_stream_washes_the_pickup_tread_and_all_its_dust` weighs fine dust and mud from the actual wheel in the stream.
- `python3 tools/vehicles/coat_cost.py DIVIDE_LOG LAKE_LOG` checks the pickup with High at 5120×1440. Use a fresh store, seed 42, automatic steps and a live `--session-log` for each drive. After the detailed view appears, hold the accelerator straight ahead for 13 s on Divide/route and 10 s on Lake/ford. Sum the coat timings on unpaused frames above 2 m/s, divide by the number of recorded steps, and require less than 1.5 ms on each course.
- `oxel-coat` → `splash_queries_visit_the_same_spots_in_order` checks ordered hits and nearest texels against a direct search. `oxel-ground` → `a_coat_reads_the_same_waterline_across_leaf_boundaries` compares grouped and individual reads across both grid pitches and missing cells.
- `oxel-lab` → `a_moved_link_keeps_its_cut_and_wears_its_own_mud` checks that identical lengths of one stem share the dry surface and keep separate films. `fallen_tree_trunk_gets_muddy_in_mud` checks that a fallen stem picks up material from the ground.
- `oxel-coat` → `an_outside_face_needs_no_shadow_rays` checks the open sky above a face and the shadow of a second plate added above it. `a_curved_skin_keeps_every_open_direction` checks a drum against tracing each ray.
- `oxel-coat` → `skimming_water_leaves_the_roof_out_of_the_scan` compares a tall box entering and leaving a pond with direct queries. It checks the same transfer of water and bounds the number of tile masks used near the waterline.
- `oxel-coat` → `skipping_pinned_spots_keeps_each_departure_in_order` compares a wet, muddy panel against a serial pass with all its spots examined at 30, 60 and 144 Hz. Every departing piece must have the same contents, position, velocity and time, in the same order.
- `oxel-coat` → `sparse_rounds_refresh_both_ends_in_tile_order` compares the saved coat and surface thickness after a few transfers against a full refresh, including a new tile and repeated transfers in reverse order.
- `oxel-ground` → `two_splashes_leave_the_dry_paint_between_them`, `a_real_impact_pays_for_the_wet_paint_only_once` and `loose_water_outside_the_pores_goes_back_as_drops` check the contact footprint, the transfer of liquid from a panel to visible paint and the water in a falling clump of soil or snow.
- `oxel-ground` → `water_soon_leaves_the_floor_at_a_few_low_points` weighs the discharge before and after five seconds, counts late outlets and checks the last drop at 30, 60 and 144 Hz. `a_lip_with_a_blocked_centre_uses_its_clear_end` reproduces a flooded rear sill. The other film tests check the bed, slopes, wind, drop sizes and conservation of water, mud and momentum.
- `oxel-coat` → `clean_glass_holds_less_than_paint_or_trim` weighs the water left by a slow dip of a clean vertical plate. `oxel_scene_render::vehicle` → `the_pickup_keeps_its_glass_trim_and_metal_separate` measures the areas of the finishes on the actual body and wheel.
- `oxel-coat` → `a_shoreline_stops_at_the_last_wet_spot`, `crossing_the_waterline_again_only_tops_up_the_film` and `moving_out_of_a_pond_releases_the_drying_mask` check the waterline, the mass removed and drying after a move. `mist_reaches_only_the_exposed_side_within_the_cloud` checks the direction and footprint of incoming mist.
- `oxel-lab` → `a_drip_reports_the_water_that_left_only_once` matches the amount, interval, diameter and origin reported to sound to the lost mass, excluding evaporation. A paused update must not repeat it.
- `oxel-ground-render` → `a_drip_is_one_drop_and_not_a_sixth_of_one` checks a lone drip from 1 to 5 mm. `a_row_released_from_a_lip_keeps_its_drop_sizes_and_area` checks the count, diameter and cross section of a whole tailgate release. The offscreen test `a_falling_drop_covers_its_disc_even_when_it_travels_or_fits_inside_a_pixel` measures the covered area and the streak length at the rain shutter speed, including diagonal motion and a 1.5-pixel drop centred on a pixel or between four pixels. `a_clear_drop_inverts_the_light_and_dark_halves_of_the_view` looks through a drop at contrasting halves of the sky and of a nearby surface.
- `oxel_scene_render::coat` → `a_frame_touches_each_changing_tile_once` and `the_card_keeps_both_endpoints_and_writes_all_gutters` count changed tiles and read the texture back on the card. Three parts blend forwards and backwards, become clean and regain a skipped state. After a muddy tile gives way to clear water the compact packet must clear all three layers of the old deposit. A second upload before drawing must preserve every pending part. Reusing endpoints sends no pixels. `snow_reprojects_to_the_last_picture_on_paint_and_glass` checks motion across the same transfer. `oxel-ground-render` → `every_loop_in_a_shader_ends` checks the bound on the walk from a texel to its copies along chart edges.
- `oxel-ground` → `meeting_streams_have_one_wet_area_and_one_lip` checks the wet area, cargo, velocity and gathered water after streams meet. `a_stream_cornered_behind_the_wheel_can_run_down_the_side` puts 393 ml behind a blocked wheel arch and balances the remaining water, evaporation and discharge eight seconds later.
- `oxel-coat` → `a_damp_door_holds_pinned_water_in_place` keeps a thin wet mark on a dirty and a clean door. `an_upright_window_sheds_its_excess_in_seconds` measures the runoff, outlet height and remainder at 30, 60 and 144 Hz. `a_crosswind_wakes_parked_drops` starts a gust after the film comes to rest.
- `oxel-coat` → `sun_and_wind_dry_a_film_where_they_reach_it`, `warmth_from_below_reaches_the_nearest_panel_first` and `the_thin_edge_of_a_wet_patch_recedes_first` compare identical patches in shade and sun, close to and away from a heater, and at the edge and centre of a patch.
- `oxel-coat` → `the_current_takes_its_share_even_when_the_tyre_rests` checks that a current and the same relative speed through still water wash away the same amount at three rates. `oxel-lab` → `sedan_gets_dirty_and_washes_like_pickup` drives from mud into a clean flooded puddle.
- `oxel-coat` → `the_load_follows_only_the_mass_that_changed` compares incremental mass and moments against a fresh coat. `oxel_scene_render::coat` → `spot_edits_match_rebuilding_the_whole_picture` compares snapshots after single changes and missed ticks.
- `oxel-lab` → `time_the_soaked_pickup` (ignored) times the real pickup with dirt and water on every part, on a prescribed course on land and in a ford. Use the play profile and an idle machine. The output gives average step time and median and p95 on the steps that trade material.
- `oxel-lab` → `the_wheel_arch_keeps_vertical_rain_off_the_tread` lifts the pickup clear of ground and spray and compares the rain reaching its body and tyres. Only the shoulders project past the wheel arches.
- `oxel-coat` → `a_gentle_current_picks_up_sand_before_clay_or_gravel` weighs the loss of each mineral under 1.83 Pa against the loose-grain and cohesive laws at 30, 60 and 144 Hz. It balances each deposit with the bed.
- `oxel_scene_render::coat` → `rain_darkens_trim_before_it_glitters` reads the rendered panels back on the card. It measures the area of darkening and bright glints, compares motion on a pinned film and running water, distinguishes wet and dry mud, and lets a patch evaporate to expose the dry surface again. Set `OXEL_WET_PANELS` to an existing directory to keep the pictures.
- `oxel-ground` → `a_stream_at_the_overlap_finds_the_outer_panel` follows water and mud where two hull boxes overlap at 30, 60 and 144 Hz. `the_tailgate_drains_onto_the_bumper` follows a broad stream that passes the end of a step. `what_met_the_truck_in_a_ford_is_on_it_or_has_left` (ignored, long replay) drives a pickup through half a metre of water, then parks it. It balances both masses every step, checks the water left in the world, and limits the thickest patch after 72 seconds at 15, 60 and 240 Hz.
- `oxel-coat` → `one_wet_row_survives_a_wide_sweep` compares the exact water uptake on a seven-centimetre channel across a wide body, with and without a cached grid, including one that exceeds the cache limit.
- `oxel_scene_render::coat` → `a_streak_on_paint_moves_before_a_deep_sheet_forms` checks motion at 75 g/m² on a vertical painted panel. `a_wet_underside_keeps_its_shape_at_grazing_angles` measures how much of the lower face of a wet plastic lip becomes a bright patch.

# Felling and bucking

[Cut and load tests](../crates/oxel-plants/src/forest/saw/tests.rs) use the
[measurements behind the saw](../crates/oxel-plants/data/FELLING.md).

- `a_felling_face_meets_the_level_back_cut_on_a_leaning_tree` measures the
  two actual planes and the back cut in world coordinates on 100 stems.
  The opening is 75°, depth a fifth of the diameter, hinge length at least
  80% of DBH, thickness 10% up to 30 mm and mismatch at most 1 mm.
  `the_saw_sets_the_height_even_next_to_an_existing_joint` checks 15 cm
  and three cuts at or close to a beam joint. Only the matching fold
  may use the saw profile when a natural break bends on the same tree.
- `saw_power_pays_for_the_swept_wood_at_all_three_rates` requires 29.3,
  24.2 and 26.45 cm²/s within 5% on spruce, pine and oak at 30, 60 and
  144 Hz. The chain must feed faster at the bark than across the centre.
  `an_inclined_face_pays_for_the_taper_all_the_way_to_the_hinge` compares
  its energy with 4096 slices of the changing trunk, to within 0.2%.
  `bar_reach_and_chip_exit_follow_the_rail_on_a_banked_cut` checks the
  actual 44 cm reach, even where the bank tips a half cut beyond it.
- `the_last_holding_wood_steers_a_loaded_tree` runs the beam through
  release on two sets of 100 spruce, pine, birch and oak stems at each rate.
  Diameter 8–80 cm, lean up to 8°, ground up to 20°, wind up to 2 m/s.
  At least 95 of each set must part and fall within 10° of the chosen lay. No fall
  may enter the rear half-plane containing the escape paths.
- `only_an_actual_bore_leaves_a_tie_at_the_rear` checks the area still
  holding either half of the stem and fracture under reverse bending.
  `back_lean_closes_the_slot_until_a_wedge_bears_on_it` tests a trapped bar.
  `another_sawyer_can_continue_the_same_tree_after_a_pause` checks that
  a second operator inherits the exact kerf after eight seconds away
  and that one tick can only pay for one advance.

[Walking and reach](../games/lab/src/craft/person/felling/tests.rs) are checked
on the resulting skeleton and tool.

- `a_sawyer_changes_sides_bends_at_the_knees_and_leaves_the_lay` follows
  the boots, palms and blade through the three cuts at 30, 60 and 144 Hz.
  It requires a pelvis below 65 cm, feet moving less than 1 mm while cutting,
  both handles within 1 cm and the bar within 2° of its plane. The operator
  must leave along a 45° route to at least 3.85 m from the stump.
- `a_sawyer_draws_the_whole_bar_out_after_a_deep_stroke` finishes 36 and
  54 cm pines, including a pull of at least 25 cm. The bar must be clear
  before rotating. At most nine withdrawals cover both sides of three
  faces, the straps and the lift. Both grips stay within 1 cm through
  approach, insertion, cutting and withdrawal.
- `a_sawyer_can_reach_the_three_faces_on_a_bank` measures 1,800 poses on
  two groups of 100 other trees, both directions of a two-sided cut and banks to 20°.
  Joints and the close mesh must clear both trunk and ground. The skin
  check uses the rendered bone weights and allows 10 µm of rounding
  error. After withdrawal the nose must be over 30 mm clear of the
  near bark along the rail, and clear the curved trunk at every sample.
- [Boot placement](../crates/oxel-walker/src/step.rs)
  `a_working_stance_moves_the_foot_off_its_mark` closes the last 6 cm of
  a stance with the rear boot already in position. A boot off by 49 mm or
  turned by 0.56 rad still calls for a step and prevents a powered stroke.
- `a_sawyer_leaves_a_wedge_in_a_cut_clear_of_the_returning_guide` checks
  the gap between the wedge and the trailing rail on every returning stroke,
  including when an operator leaves the wedge for another.
- [The lake field test](../games/lab/src/field.rs)
  `chainsaw_walks_up_to_bark_and_cuts_nothing_out_of_reach` presses the
  actual G command. The upper kerf must stay exactly as it was for all
  12 ticks of interruption and a new G must produce matching ends at a
  height of 15–21 cm. On fa3340dfd the first changed stem was already in
  two pieces and the pelvis stayed above 85 cm.
- [Saw sound](../crates/oxel-audio/src/live/impacts.rs)
  `saw_bogs_down_under_load_and_pays_by_the_second` and
  `a_running_saw_leaves_voices_for_the_break` check pitch, energy per
  second and two free mixer voices under a cutting load at the three rates.

[World storage](../crates/oxel-ground/src/atlas/store.rs) with feature `store`

- `a_world_record_shares_the_slot_limit_and_survives_an_unreadable_payload`
  reads a slot without an application record, writes two versions, and
  verifies rejection of a damaged record and a write past the slot limit.
  The preceding root must remain readable. A later edit in memory cannot
  overwrite its matching ground after a record fails validation.
- `a_world_record_holds_terrain_until_the_end_of_the_step` forces terrain
  publication midway through the same step as an excavation. The writer
  must retain the old root until the corresponding new record arrives.
- `periodic_and_cloud_saves_do_not_install_before_due` also changes a
  preview and an independent exact sheet, then submits a record. The
  database head must stay identical until the changed preview arrives.
  After reopen, both edited beds and the matching record must be present.
- `only_worked_stems_return_with_their_kerfs_and_severed_ends` round-trips
  a paused cut, resumes with a new operator, and compares both separated
  ends after another reload. Fifty untouched trees add no bytes.
- [Wood records](../crates/oxel-plants/src/forest/woods/saved.rs)
  `a_wood_record_keeps_the_original_tree_and_does_not_dig_its_pit_twice`
  restores a worked, lifted plate twice after a change of stand. Its mass,
  pit progress and wind exposure must survive. Impossible support pads,
  out-of-order notches, excess soil and an inconsistent pit frontier are rejected.
  `a_wood_record_checks_matching_ends_and_keeps_real_splinters` rejects
  unmatched edges and perches and measures the same splinters at both ends.
- [The field save test](../games/lab/src/field/store.rs)
  `a_saw_cut_and_the_hole_beside_it_share_a_world_save` reopens a real lake
  slot with an edited bed and an unfinished pine and rejects a newer wood
  version without losing the terrain.

[Contact with another tree](../crates/oxel-plants/tests/forest.rs)
`a_falling_tree_meets_its_neighbour` keeps the two sustained hangs at
their actual 30 cm stump height. The same 25 cm spruce also meets a
35 cm spruce 6 m ahead and 5 cm off its line with a 40 cm stump. Its
top must still be over 90% of standing height at 12 s. When it slides
off the crown the stems must clear one another on the same side all
the way down. Loose and hanging timber must be still at 30 s. Only
the rooted 10 cm neighbour at 6 m may still sway. In the trace its top
moved 5.8 cm from 29.5 to 30 seconds and stopped at 34.5 s. The test
requires it to settle by 35 s.

# Ground mesh guards

[Mesh tests](../crates/oxel-ground/src/mesh/anew.rs) and
[site tests](../crates/oxel-ground/src/site.rs) count work and compare
the visible vertices byte for byte with a new mesh on the same lattice.
The new mesh goes straight to the generator.

- `neighbouring_samples_share_their_original_slopes` asks for five
  overlapping slopes. Their union contains thirteen original columns.
- `a_second_look_needs_no_new_columns` counts calls at rest and on
  returning two metres to the first view. Both counts must be zero.
- `a_drive_and_its_saved_ground_read_like_new` follows a pickup,
  digs a hole, lets that tile sleep, wakes it, digs again, loads the first
  cut and takes the same mesh across new tiles and into another world.
- `oxel-lab` → `a_saved_world_refines_its_horizon_beside_the_first_ticks`
  reopens a saved terrain slot with an excavation, checks that requesting
  full detail keeps the coarse mesh live while `lab-horizon` refines off
  the tick thread, and compares every visible vertex of every piece after
  a move and a new cut against a fresh `Domain::mesh`.
- `a_changed_pool_reads_its_neighbours_only` counts 80 water and 32
  ground requests for a changed four-by-four pool.
  `the_half_cell_grid_reads_just_its_stencil` counts 17 water and 21
  ground requests for a fine cell. `a_pool_reaches_across_a_change_of_pitch`
  and `unreported_pool_neighbours_keep_the_right_slope` check water
  normals across seams and when a tile begins to move.
  `a_wave_reaches_the_last_visible_pool` puts the changed water
  outside the grid, within reach of its last pool.
- `a_new_strip_waits_until_the_view_approaches` bounds the work outside
  the visible pieces. `a_larger_radius_keeps_its_inner_grids` counts
  samples when the horizon moves out.
- `a_centre_on_two_levels_is_read_once` checks both copies of a shared
  point and counts its samples. `a_full_sheet_reads_without_new_ground`
  counts generator calls for an exact saved column and its surface.
- With the store enabled, `a_virgin_strip_can_wait_for_draw_in_a_saved_world`
  edits the new strip after the world has handed off the grid. Its vertices
  must change only in the next view. `a_saved_cut_survives_the_end_of_its_mesh_history`
  checks a cut at several distances after reopening its slot.

# Hall guards

- `only_the_wheels_in_each_fixture_reach_the_picture` checks the body and all
  four wheel slots at every hall site on entry and after the first step. Empty
  rigs must contribute no tyres, soil bins one and full vehicles four.

- `the_ball_shows_the_measured_decay_all_the_way_to_rest` checks the water
  footprint and measured heave through 6 s, including the late swings.
  `the_heave_ball_marks_the_equator_between_the_two_shells` checks the
  boundary between the matte black paint and the unpainted metal.
  `the_second_crest_ring_clears_the_equator_at_rest` checks that the
  resting equator and the reference ring are separate in the opening view.
- `dam_comparison_starts_at_overflow_and_follows_the_crest` requires the full
  32 s from overflow, with the reference over the actual retreating crest.
- `the_board_compares_at_the_same_point_and_never_extrapolates` rejects
  invented values outside the recording and ambiguous thresholds.
  `the_last_heave_sample_is_distinct_from_zero` keeps 0.15 mm legible.
- `a_submerged_slope_rolls_the_same_sand_in_the_same_time` compares bed
  transport at a single submerged face over 1/30 s, split four ways.
  `a_wide_cell_shares_its_last_sand_across_a_split_face` checks supply,
  the distribution to both smaller cells and conservation across the join.
  `the_breach_rate_depends_on_the_flow_and_not_the_frame_clock` repeats
  the 32 s overflow at 30, 60 and 144 Hz. These check clock dependence,
  independently of the discrepancy from the measured crest.

- `only_socket_contact_transmits_the_limited_torque` disconnects the socket,
  halves the torque and raises friction. Clamp force must respond to each.
- `the_same_nut_and_plate_fall_under_gravity_and_land` checks travel against
  measured turns at 1.75 mm per turn, free acceleration below the through-socket,
  both final contacts and the identity and continued display of both parts.
- `the_scene_tells_what_the_rig_reads` and `the_joints_do_not_count_ticks`
  check clamping and slip under shaking from 15 to 240 Hz.

- `a_nut_leaves_the_tool_with_its_own_velocity` compares all six velocity
  components as the flange and wheel workbenches pass a released nut to
  the world. `selecting_an_impact_driver_applies_no_torque` separates
  applied torque from residual preload and reads the weakest gasket stress.
  `a_driver_from_the_rack_has_the_selected_hammer` changes the hammer
  inertia before the operator picks up the driver and also checks both
  inertias, stiffness and release torque once the socket is on the nut.
- `the_flange_times_the_fall_between_two_known_heights` times travel between
  two marks on the pipe, allowing for the measured entry speed. A
  solver catching up after contact must not accelerate free fall at
  30, 60 or 144 Hz.
  `pipe_flange_drops_onto_braces_after_last_nut` checks the final stop.

- `the_bench_keeps_the_worker_out_of_the_sightline` checks the view on
  arrival and return. A parked pickup must leave the bench accessible
  on foot. `the_bench_marks_the_selected_fastener` cycles
  through both bolt circles. `every_craft_has_a_dashboard_that_can_be_read`
  checks all three gauges and the key labels from 620 to 1440 pixels wide.
- `eyelet_counts_read_as_whole_numbers` keeps counts legible beside the
  measured force on the storm board.

- `deposits_stop_at_the_box_even_inside_a_resident_tile` checks both
  directions across the wall and the water added to the box as snow.
  `soil_that_lands_beyond_a_wall_stays_there` keeps the apron editable.
- `the_tyre_and_carved_pad_leave_distinct_prints` checks for tread
  relief and the central ridge of the other pad before any snow falls.
- `snowfall_leaves_the_packed_floor_and_buried_tread_in_place` and
  `fresh_snow_preserves_a_track_pressed_into_old_snow` compare soil, rut
  profile and the stored tread across 5, 10 and 20 cm of fresh snow. The
  first also checks the feet of the fixed marker and the floor after excavation.
- `the_ridge_sinks_into_the_snow_as_in_its_rig_and_comes_back` checks
  the independent 249 mm spacing after 255 mm of snow and after digging.

- `the_motorcycle_rides_the_ground_on_display` changes the actual road
  and checks the response of the bike and the clock of the world.
  `motorcycle_tracks_cossalter_equilibrium_into_steep_lean` checks the steady
  turn and compares 30, 60 and 144 Hz.

- `a_ball_cannot_bounce_on_sand_it_has_pushed_away` checks that an 850 kg
  impactor stays down in the displaced sand and that the depth agrees with
  the 0.35 m drop result within 0.05 m at 30, 60, 144, 165 and 240 Hz.

- `a_cut_exposes_soil_below_the_snow_on_both_axes` draws the wall of a
  snow-covered, soil-topped rock bank at two mesh densities. The bands
  must appear at their own heights and only once.
- `sand_keeps_grains_in_both_directions_on_a_cut` measures variation over
  the wall in both directions and bounds the RMS slope of its grains on
  both axes. `grains_on_a_dug_slope_do_not_follow_the_flat_top_down`
  repeats the colour test after excavating a sloped bank in level soil.
  `the_four_tank_corners_join_the_full_thickness_of_both_walls`
  checks the two-cell rim, including all corner vertices.

- `sand_impact_starts_at_rest_five_metres_up` checks the free fall all
  the way from release before comparing penetration at three frame rates.
- `loam_compares_depth_at_the_applied_pressure` checks the measured
  abscissae and the hold at 436 kPa. `every_live_soil_bin_drives_with_force_and_torque`
  checks motor controls and actual slip across the test section at three
  rates. `the_clay_bin_reads_the_loaded_tyre_and_sand_the_deepest_rut`
  reads the same dimensions back from the wheel and ground.
- `the_puff_reaches_each_measured_cross_section` checks the path of the
  airborne cloud and the spread shown at 100, 200 and 300 m.
- `each_flume_photograph_compares_the_same_moment` checks that both
  profiles stay at the shutter time and verifies the mean depth error.
- `the_beach_gauges_have_a_smooth_flume_of_their_own` checks both beds
  and the barrier between them. A pair of antiphase waves must cancel in
  `the_wave_gauge_averages_by_phase_before_it_reads_the_crest` at 30, 60
  and 144 Hz. `the_beach_compares_at_the_four_stations` checks the largest
  discrepancy against the four plotted gauge positions and keeps the
  frames and readings together until the next complete wave.
- `the_first_rise_at_the_pole_is_timed_separately_from_the_estimate` times
  the first measured rise against the long-wave estimate.
  `the_landing_compares_both_reactions_over_the_same_interval` checks
  the averaging of support from the water against that from the bed.
  `the_landing_opens_the_throttle_after_one_second` checks that the
  first second is entirely at idle, even when two steps share a frame.
- `the_cargo_limit_ends_when_the_strap_is_removed_at_rest` checks the two
  braking runs and the cut-off of the no-slip criterion with the strap.
  `brakes_and_webbing_respond_between_pictures` compares peak slip and
  the release time at three rates.
- `the_gust_loads_the_sheet_over_the_whole_step` checks the wind ramp
  at the midpoint of each force evaluation.
  `torn_eyelets_show_the_force_that_tore_them` requires each failure to
  coincide with an overload and ends the run within the observation window.

# Rendering guards

Run these with the simulation profile of nextest.

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-ground | `a_cold_sheet_keeps_its_shore_and_its_beach` | A sloping beach above a buried ledge keeps the same height and sand volume while asleep, during the read and after it. |
| oxel-validation | `the_winch_displays_a_live_spruce_without_solid_leaf_sheets` | The post and cable are the only solid props. The measured forest supplies exactly one spruce as tension takes hold. |
| oxel-plants | `coconut_leaves_mature_before_the_trunk_gains_height`, `seedlings_do_not_get_the_crown_of_a_taller_tree` | Count and measure modelled fronds at five ages, in the open and in a stand. Check juvenile spread on all six other kinds. |
| oxel-scene-render | `palm_fronds_keep_their_ends_when_the_lens_moves` | All fronds retain their length and number from the nearest to the last level. |
| oxel-scene-render | `outer_pine_shoots_change_one_at_a_time` | A sprig on the outline keeps its size. Its needles replace its sheet at the same distance, spread across several distances around the tree. |
| oxel-scene-render | `a_saw_leaves_the_section_it_met`, `no_wood_crosses_either_end_even_at_a_fork` | Intersect the original bark triangles of spruce, pine, birch and oak at five heights from 5 cm to 2 m and three girths. Test both ends upright and leaning. Require less than 1 mm beyond the plane, less than 2 mm of edge error, matching area, no open edges and no bark lying on the end. Also cut through a ring and a fork at all four levels of detail. |
| oxel-scene-render | `end_grain_stays_put_through_sixty_jitters`, `each_half_returns_to_its_own_previous_place` | Give bark and fresh wood distinct colours. Across 60 subpixel offsets, the middle of a stump and a log must stay wood and change no more than uncut bark beside them. Read the motion buffer on the very first frame of a split, then as the two halves move apart. |
| oxel-plants | `the_inner_bark_keeps_its_width_and_tint` | Measure two settings for the strip of inner bark from its actual corner pairs. Check the requested colour on the same triangles. |
| oxel-scene-render | `a_worker_replaces_the_parent_in_one_picture`, `cost_of_the_first_cut_of_a_class` (timing ignored) | Keep the last picture until all of its new pieces are ready. On a large spruce, pine and oak, time the request and the upload in separate frames. Preparing a cut must not hold the rendering thread for 2 ms. |
| oxel-ground-render, oxel-scene-render | `room_returned_by_a_cut_can_span_old_neighbours`, `sections_return_their_room_beyond_the_horizon`, `five_hundred_cuts_reuse_their_space`, `five_hundred_visible_pairs_release_their_buffers` (last two ignored) | Reuse neighbouring gaps when a shape grows. With one pair in sight, 500 successive cuts reserve no more storage than 100. When 500 pairs leave sight or disappear, return their geometry and drop empty trailing buffers. |
| oxel-scene-render | `retinting_the_inner_bark_keeps_one_coat` | Change the tint 300 times. The colours belong to the corners and share just one of the 256 coats on the card. |
| oxel-scene-render | `a_section_that_outgrows_its_place_leaves_no_old_room`, `a_job_finished_after_the_tree_left_can_never_replace_a_new_one`, `leaving_the_wood_cancels_its_waiting_sections` | Grow the same slot through the stem and retire it. Every early allocation must come back too. A worker finishing after a tree left must not install its shape on a new tree in that place. |
| oxel-scene-render | `the_two_sides_of_a_felling_cut_stay_put` | Repeat the sixty jitters over the back cut of a stump and its log, with the sloping notch and torn hinge in place. All 6,000 samples on each side must show fresh wood and vary no more than the neighbouring uncut stem. |
| oxel-scene-render | `a_waiting_bar_only_needs_its_latest_position` | Hold a worker for 100 advances. Keep just one job and the original tree on screen. Two uploads must show the first and last cuts, with no other work queued. |
| oxel-scene-render | `shortening_a_log_keeps_the_first_notch_and_tear` | Probe the notch, hinge and back cut at the butt of a log. The same rays must hit exactly the same wood while making a new relief cut at the other end and after it parts. |
| oxel-scene-render | `the_bar_removes_only_the_wood_it_passes_through`, `a_plunge_ends_at_the_nose_of_the_bar`, `a_bar_advances_in_the_picture_of_a_standing_tree` | Pass rays through the two half widths of a 9 mm inclined slot and along it. Keep the strap of a bore and move its end by 0.5 mm. In the rendered picture the area of fresh wood grows as the bar enters and grows again when the wedge comes out. |
| oxel-scene-render | `opening_the_notch_leaves_matching_sawn_faces_and_a_torn_hinge`, `a_tree_that_snaps_under_the_saw_keeps_the_tear`, `an_early_break_keeps_the_upper_slot_on_the_log`, `a_bucked_log_has_one_flat_face_and_no_hinge`, `a_supported_log_can_be_cut_through_from_one_side` | Across four species count the two pairs of notch faces before the wedge drops, then the two faces left, the back cut and the relief of the fibres confined to the torn strip between them. Verify both ends after release and a split part way through. On a log either two opposing cuts or one through cut leave a flat end at all four levels. |
| oxel-scene-render | `cost_of_moving_the_bar`, `the_saw_opens_a_notch` (ignored) | Time all four meshes of an advancing cut and a severed stump in the timed profile. Set `OXEL_SECTIONS` to an output directory for close views through the successive cuts in daylight. |
| oxel-scene-render | `rays_see_the_other_side_of_the_cut` | Turn the ground into a mirror and place the sawn face behind the eye. When the card can trace rays, only that face can return green. Check the reflection before, during and after its appearance. |
| oxel-scene-render | `shadows_end_where_the_stump_does` | The same slot holds a short stump and then a taller one. Check the shadow on flat ground against its old length and compare rays with shadow maps. |
| oxel-scene-render | `folding_the_sawn_hinge_does_not_add_a_disc` | A natural tear still needs the two overlays of splinters. A sawn hinge already has two faces and cannot grow another pair as it folds. |
| oxel-scene-render | `cost_of_two_hundred_stumps` (ignored, timed profile) | Time preparation, GPU and elapsed frame time for 200 stumps of different heights, flat or with notches and torn hinges, and for uncut stems. Compare on the same device with timestamp queries. |
| oxel-ground-render | `a_detached_frond_does_not_move_with_the_trunk` | Moving the stem a metre carries an attached frond with it. After release the same motion must leave its centre within half a pixel. |
| oxel-ground-render | `fallen_wood_reflects_the_sky_when_wet` | Change the reflected sky over shaded wood at a grazing angle. Dry wood returns little blue light and a film of rain restores the reflection. |
| oxel-ground-render | `natural_ground_uses_the_selected_shader_folder` | Load a separate set of shaders. The grass and asphalt must come from that set too. |
| oxel-ground-render | `the_eye_still_adapts_over_a_dim_coast`, `a_climb_at_night_has_no_flash` | Check the neutral gain at 10° sun and every kilometre through the fade to space, with controls for manual exposure, night, high sun and spacecraft sun overrides. |
| oxel-ground-render | `small_clouds_have_folds_at_the_same_radius`, `fading_the_detail_does_not_change_the_mean` | At the same distance from each size of curled cloud core, density must vary by more than 15 levels out of 255. Round bumps varied by less than two. Check the mean as detail fades. |
| oxel-lab | `python3 tools/lab/clouds.py LAB OUTPUT` | Fly over the bay at 10° sun. Check daylight on land and sea, warm and cool cloud faces and the red excess from showers in two clear gaps over open water. |
| oxel-ground-render | `cloud_rims_stay_bright_and_band_limited` | Outer cloud rims (`full <= 0.44`) receive zero crease darkening while dense interior creases stay shaded, and bank noise octaves fade out before the half-res Nyquist limit (`2 * pixel`). |
| oxel-sky | `smoke_column_rises_continuously_without_lumping_into_one_top_ball`, `blast_dust_forms_a_rolling_ground_skirt_and_conserves_mass`, `repeated_blasts_and_nearby_dust_do_not_hijack_skirt_rings` | A stationary fire rises as a linked column matching across 15, 60 and 240 Hz without snowballing into a single top ball; a ground blast raises a rate-invariant central plume and closed four-quadrant low dust skirt while conserving mass; repeated blasts and nearby dust never hijack skirt rings. |
| oxel-ground-render | `smoke_and_dust_edges_break_up_into_turbulent_billows` | Dense smoke and dust rims break into carved clefts and protruding sunlit/shaded billows instead of a smooth capsule or ball, with zero leak past 2.5× radius. |
| oxel-ground-render | `dust_hides_a_box_only_as_far_as_its_face`, `flying_gravel_keeps_its_colour_in_front_of_a_box` | Move past a glazed box in a dust plume and compare light reaching the eye with a fine integral up to the box. A stone flying in front keeps its own colour. |
| oxel-ground | `landed_stones_rest_on_their_drawn_bottom_without_hovering`, `unique_fine_directions_match_all_drawn_corners` | Turn stones of four sizes on hard ground and gravel. Their lowest drawn corners must touch the hard surface or settle into loose material without passing through the layer. |
| oxel-ground | `a_shape_cannot_press_through_the_bed`, `a_saved_shape_loses_only_the_recess_below_its_old_bed` | Press the same rigid shape through a thin gravel cover and into a deep bed. The shallow print ends at the bed, and reopening an old print keeps the rim and valid detail while repairing its recess. |
| oxel-ground | `a_saved_shape_respects_the_packed_bed` | Reopen a shape saved 90 mm into a layer with 100 mm loose and 77 mm packed mud. Heal at the packed bed while keeping its rim, finer relief and a live imprint in the same tile. |
| oxel-ground | `landed_stones_rest_on_sloped_and_seamed_beds`, `cached_stone_reprobes_when_grade_changes_at_fixed_centre_height` | Check each rotated corner against the ground below it on paved slopes and loose gravel. Tilt the ground without changing its centre height, then edit a neighbouring tile under the edge of a stone. |
| oxel-ground | `landed_stones_clear_ridges_peaks_and_twisted_beds` | Compare the underside of each stone with the terrain across its entire footprint. Check ridges, buried peaks and saddle surfaces where the closest point lies between corners. |
| oxel-lab | `blast_on_dry_ground_raises_a_rolling_dust_skirt` | Firing the Blast tool on dry ground raises a linked multi-quadrant rolling dust skirt wider than 8 m in saved air. |
| oxel-ground-render | `traced_skylight_reaches_only_the_open_part_of_a_hollow` | Give one half of a level bed a 40% opening to the sky and the other a clear view. Check the ratio of indirect light with one filtered and eight unfiltered rays. The same sun must add the same light to both. |
| oxel-ground-render | `traced_low_sun_keeps_shaded_slopes_cooler_and_porous_ground_backlit` | Under a low sun with ray tracing, a shaded slope tilted away from the sun must receive dimmer, bluer skylight than one tilted towards it, and porous ground viewed back-lit at a grazing angle must keep Oren-Nayar backscatter over Lambertian. |
| oxel-ground-render | `a_sloped_print_has_the_same_depth_from_every_side`, `a_print_stays_on_its_floor_across_a_crease` | Recover an imprint floor from the G-buffer across eight angles and three distances. Allow at most one output pixel against the height of the ground and its vertical relief. The crease variant looks through a flat shoulder into a 1:2 slope. |
| oxel-ground-render | `changing_a_print_drops_only_its_motion_history` | Stamp a print between frames. The changed tile loses its reprojection history for that frame, with motion still known away from it and restored on the next unchanged frame. |
| oxel-ground-render | `a_boot_in_a_print_receives_light_through_the_open_top`, `a_mirror_sees_a_boot_below_the_original_terrain` | A boot above a deep print's floor must receive sunlight and show in a reflection. The original terrain surface must not hide it. |
| oxel-ground | `high_keeps_a_narrow_edit_at_ten_metres` | Compare a narrow ridge against the finest samples at 2, 5, 10, 20 and 40 m. Report error at 1117 and 1440 pixels high and bound the 10 m ridge by one pixel. |
| oxel-ground-render | `ground_scans_use_the_output_pixel_footprint` | Keep the render size fixed and double the output size. A synthetic ground scan should recover contrast as a smaller output-pixel footprint resolves more of the pattern. |
| oxel-ground-render | `grains_write_both_sides_of_the_contact_plane`, `loose_grains_cover_part_of_a_sole_at_contact` | Recover heights from the depth image of level gravel, sand, dirt and mud. Peaks and hollows must straddle the support plane. A thin sole just clear of the plane must show between the stones and disappear below them in both drawing paths. |
| oxel-ground-render | `fine_contrast_of_the_ground_has_no_gap_at_a_middle_distance` | Draw level mud, gravel, sand, dirt, grass, rock, asphalt and snow from 1.7 and 4 m under a high and a low sun. The contrast of what is one to three pixels wide may not dip by more than a tenth between a nearer and a farther ring. Snow was smooth at 6 m and grass at 15 m. `ONLY=snow,grass` draws some of them. |
| oxel-ground-render | `pressed_ground_keeps_its_grain` | Draw level mud as it was laid, packed, and under a flat sole at 2, 4, 6, 8 and 12 m. Pressing flattens lumps wider than 3 cm, and at least 86 % of the fine contrast stay. It was seven to eight tenths, and all grain was flattened with the lumps. |
| oxel-ground-render | `packed_mud_loses_no_grain_at_once_as_pixels_widen` | Look down on dry packed mud from 40 m through a wider and wider lens, as it is and scaled up 1.7 times, in light that follows the slope alone. The share of fine contrast that packing leaves may drop by 15 % at most while a pixel gets a tenth wider. Scaled up it lost 21 % at once, grain that the larger picture still showed. |
| oxel-ground-render | `a_picture_without_grain_passes_no_comparison` | Give both comparisons of fine contrast a black, a grey and a white picture, and one that only its rounding to eight bits makes uneven. None of them counts as a reference. A black picture used to pass both. |
| oxel-ground-render | `settled_snow_has_millimetre_relief_and_packs_flat` | Read the height of settled and pressed snow above the simulated surface. The first has about 1.8 mm RMS relief, the second less than half as much. Neither moves the mean bed by 0.5 mm. |
| oxel-ground-render | `hollow_below_coarse_mesh_does_not_self_shadow_with_rays` | Render near gravel with signed relief depth and ray tracing on (1 and 8 samples). Deep hollows below the coarse ray-scene triangles must keep sky and sunlight instead of turning pitch black. |
| oxel-ground-render | `distant_mountain_pines_do_not_flash_on_a_slow_pan`, `resident_mountain_pines_do_not_flash_on_a_slow_pan`, `a_wood_above_the_eye_stays_on_the_side_of_the_picture`, `distant_wood_keeps_windblown_tips_at_the_edge` | Pan by eighths of a pixel at 560 m. Compare the change in shade to a 64-sample reference in native and temporal modes on both sides of the forest streaming distance. Look up from a valley and count crowns at the edge of the frame. At 1.2 km, bend a tip across the side plane and turn away and back in both lighting paths. |
| oxel-lab | `every_rock_and_prop_keeps_its_profile`, `every_floor_shape_keeps_its_profile` | Five orthographic views of every embedded shape and detail compare both spans and edges at the first visible distance (1.25 px), covered area (15%) and mean linear colour (0.06). Cutout leaves which fold away first are compared at the handover. The last cut of a cone or pebble must fit in 24 triangles. A log used to lose 46 pixels in width and signs lost their footing. |
| oxel-lab | `every_species_keeps_its_crown_in_the_distance` | The same views, edges, covered area and colour for living crowns. Include young and full-grown trees in the open and in a wood. |
| oxel-lab | `every_species_keeps_its_winter_crown_in_the_distance` | The same five views with snow and again on snags. A snowy spruce used to lose four fifths of its cover, and a dead palm bore fruit only up close. |
| oxel-plants | `grass_cuts_only_drop_blades_that_have_closed` | The four grasses have opaque strips with separate edge normals. At every change of index count, the omitted strips have already shrunk to their roots. |
| oxel-plants | `a_nettle_bank_has_a_summer_stand_of_shoots` | Count distinct roots in the mesh at all four distances. A full summer stand has about 270 shoots per square metre, with four per clump and three, two and one left as the eye retreats. At a tenth of the peak share the bank still has 45–60 shoots per square metre. A bare patch has none. |
| oxel-plants | `varied_meadow_and_fern_growth_forms_are_present`, `a_bank_a_pasture_and_a_hot_glade_do_not_share_the_same_grasses`, `sparser_meadows_keep_the_same_plants_in_the_same_places` | Check distinct meshes, attached flower heads and pinnae, raised moss, site and season preferences, and that the farther tiles are literal subsets. |
| oxel-validation | `meadow_varies_far_and_keeps_pad_clear_of_tufts` | The exhibit apron stays clear. Count live grass in the surrounding meadow and in its 54–70 m ring. |
| oxel-ground-render | `a_nearly_full_floor_keeps_both_tiles` | Lay six plants and all but ten places, lift the six, then lay four and six. Both must fit: an allocator that tried the gap before the free end lost the second tile. |
| oxel-ground-render | `reeds_stand_above_a_metre_until_something_presses_them` | Measure a 2.3 m reed beside a half-metre scale, under a board at 1.5 m and after it rises. Clear air used to cut off everything above one metre. |
| oxel-ground-render | `cut_out_leaves_cover_as_much_from_afar` | Measure a green bush against equally bright blue in linear light. Moving from cutouts to a distant crown must change projected cover by less than 12% per step. |
| oxel-ground-render | `thinning_keeps_the_cover` | Move away from a field of upright half-metre sheets until one in ten remains. Green cover must stay within 40–130% of the first view with less than 12% change per step. |
| oxel-ground-render | `snow_bends_the_grass_and_leaves_pale_straw` | A half-metre blade bends sideways and turns pale in shallow snow. With 10 cm on the ground the tip stands 11–21 cm above bare soil. At 22 cm it is buried. |
| oxel-ground-render | `thin_snow_breaks_the_green_rim_of_moss` | Draw a cushion with sloping sides under 12 mm of snow. Measure the remaining footprint and snow on the exposed shoots. At 85 mm the cushion is covered. |
| oxel-ground-render | `an_old_track_does_not_catch_an_overhanging_reed` | Press a leaf extending over a board from a root 40 cm beyond it. The board bends the tip. After it leaves, the track must not hold the tip down. |
| oxel-ground-render | `wind_runs_across_a_meadow_and_its_skyline_two_hundred_metres_away` | Through a long lens at 200 m, turf alone has to break the soil skyline and catch moving light under wind. Both measured differences used to be zero. |
| oxel-ground-render | `turf_crowns_and_labels_stop_at_the_cut` | Read turf, crown cover and soil label strength in separate colour channels at 224 m. All three appear on a grassy slope and end at its cut face. |
| oxel-plants | `the_outer_tiles_have_the_same_stones` | Asking for stones alone yields the same packed instances as asking for the whole tile. |
| oxel-scene-render | `stones_keep_their_places_in_every_tile` | Every level of the tile cache keeps the entire stone population. |
| oxel-scene-render | `a_pixel_wide_rock_is_whole_even_at_the_side_of_the_picture` | A one-pixel diameter remains outside the fade band at the centre and edge of a 5120 × 1440 view, including beyond the shadow rays. |
| oxel-ground-render | `floor_motion_follows_wind_pressure_and_new_tiles` | Wind and pressure move the previous positions of both opaque blades and cutouts. A new tile starts without history. |
| oxel-ground | `leaving_stops_even_the_first_row_of_far_land` | An abandoned read stops before another column, even mid-row, and appends no partial rectangle. |
| oxel-ground | `every_box_keeps_the_column_and_its_two_centred_slopes` | Across all ten levels the three rolling rows give the same bytes as sampling the centre and its four neighbours independently. |
| oxel-ground-render | `coarse_reads_end_just_beyond_the_mesh`, `a_box_that_moves_reads_what_is_new_and_nothing_twice` | Far reads cover the mesh with filter room at large and negative coordinates. Check every texel after jumps, resizes and moves across the end of an image. |
| oxel-ground-render | `all_the_boxes_let_go_when_the_picture_leaves` | Leaving a world cancels work in progress and waiting requests before the loaders join. In a live High view of Planet at River bay, drive, quit while the land loads and reopen the same store. Check exit within two seconds and probe the last stretch of ruts after reloading. |
| oxel-ground-render | `bounded_print_mips_match_dense_across_windows_wraps_and_invalidation` | Partial tyre print mip rebuilds retain 16 × 16 slot roots and match dense full-tile unpacking and reduction bit-for-bit across negative keys, wrap collisions, blanking, invalidation, and differing fine/wide rectangles while reducing CPU time. |
| oxel-ground-render | `closing_during_the_first_scan_skips_the_rest` | When the window closes in the opening view, stop decoding scans between layers. Repeat the live Planet exit during the first picture, shader compilation and handover. |
| oxel-ground | `closing_during_the_first_look_leaves_the_next_rows_unread`, `closing_between_read_and_draw_discards_the_unfinished_grid` | Closing a live grid stops both passes before taking more rows and leaves no partly updated picture. |
| oxel-ground (store) | `a_long_saved_drive_refreshes_only_the_levels_that_fell_behind` | Cross 1,280 changed tiles with four observers. Count vertex samples, keep recent views incremental and refresh paused views one ring at a time, nearest first, both parked and moving. Compare each with a new mesh. |
| oxel-ground (store) | `a_long_saved_drive_refreshes_only_the_levels_that_fell_behind`, `the_last_copy_of_a_bed_gives_its_space_back`, `distant_cuts_keep_the_settled_bed_across_restriction_and_a_late_open` | Two distant reads spanning 1,280 altered tiles must generate no new columns and preserve the exact integrated rise. Compare a sloping, snowy cut before and after dropping the retained bed. Clones must share the 4 MiB allowance and return their space. |
| oxel-ground (store) | `a_distant_square_reads_each_family_once` | Edit water alone and water, soil and snow across changes of pitch. Count each four-cell group at most once for the footprint (none when solids stay put) and compare the integrated rise bit for bit with individual solver reads. |
| oxel-ground | `a_quiet_edit_can_switch_the_water_to_pools` | Apply a subthreshold water step, pore seepage or dry snow warming to an unaltered coarse tile with a pool. Compare the next mesh with a freshly rebuilt one. |
| oxel-ground (store) | `a_late_open_over_the_bed_budget_matches_uncached_ground` | Alter 2,176 tiles before opening a slot. Check the 2,048 retained beds and their neighbours against an uncached view at two distances. |
| oxel-lab | `closing_either_prevents_the_first_save_or_waits_for_it`, `the_starting_wheel_loads_before_the_first_contact` | Closing during startup either prevents the slot from opening or waits for it. Also quit just after travelling and reopen each visited slot. Even with a cold shader cache the Linux process must return success within two seconds. |
| oxel-chunks (disk), oxel-lab | `closing_during_verification_stops_between_pages`, `closing_during_open_never_replaces_the_existing_slot`, `closing_after_verification_still_publishes_the_last_write`, `closing_before_the_opening_slot_skips_first_contact` | Close during a cold read of a large existing Planet slot. Stop the opening scan within two seconds. Reopen the slot and verify the previous edits. A stop flag after opening cannot cancel any write. |
| oxel-chunks (disk) | `a_clean_slot_probe_reads_only_the_header_and_marker` | Commit over 4 MiB to a local save slot, close it cleanly, and check that reopening's compatibility probe reads under 512 KiB instead of scanning every page. |
| oxel-ground (store) | `parallel_store_open_matches_saved_ground_and_stops_on_close`, `opening_a_slot_loads_clouds_without_waiting_for_background_collection` | Reopen 49 inner, outer and distant saved tiles through batched reads, parallel decoding and deferred background reads for coarse outer tiles without generating each resident tile twice, checking bit-equal cells, rubble and overviews, clean interruption mid-open, and loading saved clouds without waiting for background history collection. |
| oxel-ground | `a_live_print_sends_only_its_changed_cells` | One new tyre mark changes just its cell. A veil keeps the existing allocation and changes no shape. Removing a mark still clears the old shape. |
| oxel-ground | `a_fresh_domain_restores_the_same_system_clocks` | Restore a fresh world before its first step. Saving again must keep the same bytes, including which systems have seen their inputs. |
| oxel-ground | `disjoint_mud_drivers_share_the_solve_and_keep_serial_effects`, `trucks_sharing_wet_mud_keep_their_turn` | Shuffle eight drivers between steps at 30, 60 and 144 Hz. With workers available, independent trucks must share a solve. Compare every vehicle and the final checkpoint against wheel order, including three trucks sharing wet mud. |
| oxel-server | `the_host_keeps_the_same_poses_and_ground_at_every_worker_count` (ignored) | Drive eight pickups through the Grounds mud with 1, 6 and 8 workers in fresh processes. Compare all 1,440 driving poses and the final ground checkpoint. Time the same drive with `--profile-traffic`. |
| oxel-ground (store) | `moving_contacts_repeat_in_time_then_yield_to_exact_texels`, `a_late_tile_keeps_only_newer_paint_until_the_next_revision` | Replay 60 km/h contacts sampled from 30, 60 and 144 Hz hosts on two viewers. Miss two samples on one. Require over 99% coverage, less than 0.25 mm mean relief error and exact agreement after repair. Keep newer paint while a preceding sample finishes. |
| oxel-ground (store) | `a_display_revision_can_switch_layer_change_veil_or_leave`, `a_tile_recreated_between_views_has_no_old_rows`, `a_bad_update_leaves_the_last_good_picture_intact`, `a_remote_picture_never_reaches_ground_or_either_save` | Change one cover without the shape, switch layers, leave the tile, reject malformed changes and keep remote display out of the solver and both save formats. |
| oxel-ground (store) | `fitted_sizes_have_distinct_bounded_castings` | Reuse a tread only at its fitted width and radius. Cycle more than twice the mounted tread limit, then request the first size again. |
| oxel-server | `own_tracks_reach_the_predicted_rear_tyre`, `provisional_contacts_never_enter_the_world`, `a_numbered_sole_does_not_predict_a_rolling_strip` | At 60 km/h with 0, 50 and 100 ms round trips, a rear tyre must leave less than half a metre of daylight at 30, 60 and 144 Hz. Every received picture replaces provisional marks, checkpoint bytes stay identical and a shaped contact never rolls as a wheel. |
| oxel-server | `both_drivers_find_their_tracks_on_return_and_restart` | Sample two real loopback players at 30, 60 and 144 Hz while dropping and delaying QUIC packets. Park one pickup and dig while its driver is away. After a live return and a fresh host with reversed arrival order, both players must recover the pit, both pickup identities and positions within 5 cm, and identical height and mark words on a trail tile per pickup. |
| oxel-server | `two_views_recover_a_lost_page_ignore_a_late_page_and_return`, `a_stalled_connection_keeps_one_bounded_tile_and_serves_the_nearest_first`, `moving_views_converge_at_every_texel` (last one ignored) | Miss a whole page, reject delayed fragments, move the subscription away and back, then compare every print word and cover. The loopback proof follows eight seats in rain and dry weather through braking and a stationary target. |
| oxel-systems | `signed_steps_round_trip_and_require_a_complete_stream` | Encode every signed residual from −8191 to 8191. Decode the extremes after a long run of zeros. Reject truncated packets, trailing bytes and a wrong endpoint. |
| oxel-ground | `first_layer_keeps_every_mark_and_is_within_one_millimetre`, `fine_changes_apply_to_host_centres_after_a_cover_and_a_new_contact`, `a_noisy_tile_falls_back_to_bounded_dense_words` | Round and restore every packed height and mark. Apply detail after provisional paint and a change of cover. Reject short streams and bound even a tile of random words. |
| oxel-server | `relative_ground_survives_exits_resets_and_the_integer_limits`, `every_small_code_and_large_ground_sample_round_trips` | Restore every quantised field after a tile leaves and re-enters the subscription, including large coordinates and integer limits. |
| oxel-server | `oxel-server --traffic` | Count requests and replies per simulated second for the fast buggy and up to eight drivers in two formations, with and without rain. Each seat stays below 100 kB/s driving and 300 kB/s digging. |
| oxel-ground (store) | `a_drive_keeps_every_tread_texel_when_the_map_reopens`, `the_buried_print_survives_the_snow_and_the_snow_print` | Drive at 30, 60 and 144 Hz, leave the map and compare every relief, mark and cover byte. Bury a print, press into the snow, restart, uncover the first print, then cut it away. |
| oxel-ground (store) | `rain_during_burial_stays_off_the_uncovered_print`, `dry_time_cannot_close_a_print_in_newly_wet_mud` | Compare an uninterrupted visit with a restart after uncovering a sheltered print or wetting dry mud, before the next check. |
| oxel-ground (store) | `dry_checks_keep_the_last_print_band_and_its_cells` | A minute of dry checks leaves the shared texels and the encoded band unchanged. Save rain exposure even before its first visible effect. |
| oxel-ground (store) | `a_scuff_returns_after_eviction_and_a_cold_read`, `closing_into_memory_keeps_a_cold_mark_and_an_old_unmarked_slot`, `rain_while_away_is_counted_once_after_reopening` | Evict all marks, clear the reader cache and return. Keep generated ground unedited, read an older slot, recover marks when detaching, and count rain once across visits. |
| oxel-ground (store) | `a_stalled_writer_never_pairs_a_new_rut_with_an_old_print`, `prints_made_during_a_cold_read_overlay_only_their_own_texels`, `an_overhanging_mark_keeps_its_sleeping_ground` | Hold the disk, change a rut and its print twice and check the previous root, pending pair and final root. Press across a sleeping tile or a preview and preserve the other texels. |
| oxel-ground (store) | `held_transfers_count_once_toward_the_soft_limit`, `restaging_a_receiver_keeps_its_gain_until_the_donor_arrives` | Hold a terrain transfer while the disk writer is busy. The receiver keeps its soil when staged again. Held sheets count once towards the next write and always towards the memory limit. |
| oxel-ground (store) | `exact_words_and_bounded_masks`, `reject_unknown_truncated_or_ambiguous_print_rows` | Round-trip every 16-bit height and mark combination. Reject invalid masks, incomplete layers, duplicates, invalid times and unknown versions. |
| oxel-ground (store) | `storage_of_a_metre_of_track`, `two_kilometres_of_tread_in_a_world_slot` (ignored, timed profile) | Compare sparse raw cells with packed bands over 36 m of fitted buggy and pickup tyres, boot soles and a pair of synthetic 600 mm tracks. Write a separate 2 km buggy trail with and without its print bands and compare file lengths. |
| oxel-ground (store) | `successive_saves_compare_against_the_same_generated_ground` | Fill, drain and empty a cell. Read the published depth after each save. The writer must visit the generator only on the first edit. |
| oxel-ground (store) | `a_long_trail_reuses_the_unchanged_start_of_each_tile`, `a_generated_comparison_keeps_every_bit_of_the_ground` | Save 1,024 terrain tiles, a subset, then the whole trail. Sleeping tiles still within the byte budget need no second visit to the generator. Check each scalar, including signed zero, and the space for 1,600 Divide tiles. |
| oxel-ground (store) | `closing_and_explicit_saves_do_not_wait_for_the_slot_timer` | A flush covers all queued changes at once. Closing the channel with a pending edit still delivers that edit. Repeat the live quit check after driving for a minute on wet ground and reopening the slot. |
| oxel-ground (store) | `a_sweep_comes_when_the_next_save_could_fill_the_slot`, `pressure_releases_intermediate_ticks_before_the_first_64` | Bound old history by the bytes written as well as by file growth. Keep both the generated and the latest published ground. |
| oxel-ground (store) | `closing_and_explicit_saves_do_not_wait_for_the_slot_timer`, `a_sweep_comes_when_the_next_save_could_fill_the_slot` | Close while an automatic save falls behind. Write the remaining edits together. Defer history collection only if doubling the estimated use fits. |
| oxel-ground (store) | `a_sweep_comes_when_the_next_save_could_fill_the_slot`, `short_visits_cannot_keep_every_old_root_alive` | Reopen a large slot with room to spare. Across 67 short visits, keep a cancellable preview intact, attach and queue the next change while the writer is stopped, then recover the last clock and reclaim old roots. |
| oxel-ground (store) | `a_wet_drive_reclaims_history_in_the_pause_between_saves` | A 272 MiB slot doubled after 49 MiB of changes. Check retained roots on arrival and reclaim space after three 11 MiB saves. |
| oxel-ground (store) | `live_capture_matches_full_clone_and_expand_at_every_level`, `busy_writer_defers_live_captures_until_ready_or_retirement`, `staged_retirements_defer_live_captures_and_stay_reachable`, `killing_between_staging_and_publishing_keeps_balanced_disk_and_publishes_after_interval`, `staged_retirements_bound_memory_when_writer_stalls` | Capturing live patches expands columns, rubble and leaf shapes in parallel with a single stock pass matching full clone+adapt at levels 0–3, stages retiring tiles up to the byte cap while the writer is busy or cooling (keeping them reachable for wakes, pictures and clients, preserving balanced roots on a hard kill between staging and publishing, publishing on the first non-moving tick once ready, and bounding staged memory under sustained disk stalls). |
| oxel-chunks (disk) | `a_crash_mid_collection_keeps_the_committed_world` | End a process after the first sync of history collection. Reopen the same slot, check its generated and latest roots and every changed byte, then collect again. |
| oxel-lab | [Final blind trace](../games/lab/REPLAY.md) | On two copies of a long Divide drive, take a grid of probes across saved tracks at the edge of the active terrain. Run `--blind --frames 1 --store DIR` three times on each. The last record must agree on soil, height, ruts, water and pitch, even with reads still pending at frame zero. |
| oxel-lab | `every_surface_has_motion_and_a_picture_test` | The solid floor writes motion, and its shadow fragment only writes depth. |
| oxel-lab | `host_install_leaves_no_pending_prediction_scan`, `moving_host_install_matches_unadvanced_cursor_and_avoids_rescans` | Advancing the client edit cursor past its own host installation inspects zero cells on a following empty delta while still reverting subsequent local predictions and matching unadvanced installs across moving windows, exits, and re-entry. |

# Quiet ground

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-lab | `a_pass_that_finishes_asleep_counts_once` | Charge the pass that goes to sleep on its first call. Leave it out on the next tick. |
| oxel-ground | `wind_reads_an_archived_slope_only_once`, `a_whole_tile_and_its_single_cells_lie_alike` | Read a saved slope and a new slope together. Match the individual covers and original heights. Generate at most one sheet with its rim per tile and no columns when the exact sheet already answers the question. |
| oxel-ground | `the_wind_sees_cooling_snow_even_without_a_saved_edit` | A whole sheet and its individual cells must give the wind the same cooled snow after twenty seconds out of view, even when no edits were saved. |
| oxel-hydro | `retained_melt_stops_at_the_shrinking_capacity` | Compare ice, depth, retained water and heat with the full column just before and after the first drop. Cover both pore space and capillary retention. |
| oxel-ground | `retained_melt_leaves_the_flow_graph_until_the_first_possible_drop`, `the_first_overflow_preempts_the_draw_order` | Warm and cold cells in one tile need no faces while every drop stays in the snow. Restore the tile before 4.25 s when the first cell spills. |
| oxel-ground | `a_warming_snowpack_over_damp_soil_is_held_by_sampling`, `a_dry_tile_with_no_wet_neighbours_sleeps_after_slides_rest` | Retaining snow over damp equilibrium soil retires into heat sampling across 30, 60 and 144 Hz; dry tiles with no wet neighbours, pending bank checks or wake halos sleep once slides rest. |
| oxel-ground | `retained_ice_and_liquid_follow_the_column_until_a_wheel_returns`, `a_distant_wheel_compresses_todays_snow` | At 30, 60 and 144 Hz check a mixed pack every second for 57 s. Allow 0.2 nm of water equivalent per cell and 2 nm of depth. Catch up before a returning contact or remote wheel changes it. |
| oxel-ground | `a_new_sky_or_a_large_step_closes_the_old_heat_interval`, `a_checkpoint_preserves_the_draw_order_and_the_unbooked_tail` | End a warm interval under its original forcing. Restoring mid-round must keep the same stocks, contact surface and checkpoint bytes. |
| oxel-ground (store) | `durable_snow_includes_the_tail_without_advancing_the_live_clock` | Write all heat through the barrier, leave the live simulation unchanged and recover all phases when reopening the slot. |
| oxel-ground (store) | `a_listed_tile_that_is_not_on_the_disk_is_skipped` | List ground or a print that the disk lacks: under the player, in a coarse ring, visited later, and below a fresh print. The world must open with the generated ground there, take a cut in it, save and open again. |
| oxel-ground | `the_budget_is_flat_and_every_tile_gets_a_turn_at_every_tick_rate`, `service_resumes_in_order_after_removals_and_reload`, `heat_rows_cost_one_budget_and_book_both_sides_of_the_exchange` | Draw 1,024 times a second at 200 and 2,000 tiles. Each address occurs once per round, within four seconds. Compare elapsed heat, latent transfer and grouping into serial and parallel batches. |

# The person and the clothes

The [walker checks](../crates/oxel-walker/src/draw/asset.rs) read the shipped
meshes. Enable the `draw` feature of `oxel-walker`.

Scale references for this model include [upper lid hair counts](https://www.ncbi.nlm.nih.gov/books/NBK537278/),
[lash diameter](https://pmc.ncbi.nlm.nih.gov/articles/PMC6833320/) and
[NIOSH table 11](https://nap.nationalacademies.org/resource/11815/Anthrotech_report.pdf#page=29)
for the distance between the angles of the jaw. The [pack fitting guide](https://www.osprey.com/my/en/fitting-learning/size-fit)
shows where the padded straps meet the shoulder. The tolerances below are
for this mesh, including the thickness of its padding and buckles.

- `short_separate_lashes_on_each_upper_lid` checks both counts, widths and lengths
  and rejects a strip across either eye.
- `a_broad_jaw_with_a_clear_angle_and_chin` measures both sides at the angle of
  the jaw and across the front of the chin. `skin_around_the_ears_and_jaw_has_no_open_edges`
  welds texture seams and looks for missing faces at all three distances.
- `the_mesh_was_made_around_the_skeleton` and
  `a_person_stands_on_the_ground_and_faces_forward` check joint positions,
  sole heights, stature, foot length, weights and triangle counts.
- The [fitting checks](../crates/oxel-walker/src/draw/fitting.rs) bend the final
  meshes. `the_harness_and_fasteners_follow_the_jacket` measures the distance
  from each piece to jacket triangles while standing, running, crouching and
  swimming. The first two commands below also check the driver seats. The
  last draws those poses without the vehicle obscuring the harness. Add
  `--base-body` to inspect the shoulders, elbows, hips and knees instead.
  `OXEL_FITTING_MESH` can name another build of the outdoor model.
- `the_reference_is_complete_and_wears_fitted_shorts` checks coverage at the
  waist, thigh hems and exposed skin. `the_shoulders_elbows_hips_and_knees_keep_their_skin`
  checks the distribution of local stretches on each side during those poses.
  `the_reference_body_is_only_for_headless_pictures` checks that `--base-body`
  is rejected outside `--headless`.
- `a_muddy_cuff_does_not_tug_the_waistband` and
  `the_trousers_hang_from_the_hips_while_the_knee_folds` rotate one thigh
  and bend its knee on the shipped mesh. Check the upper jacket, seat,
  supporting leg, moving cuff and the compressed fabric behind the knee.
  `the_trouser_seat_is_continuous_across_the_centre_seam` checks even edges
  below 5 mm. `the_open_knee_and_the_two_faces_of_its_fold` checks the
  height of the fold and its surface normals.
  `both_sides_of_a_material_seam_stay_together_at_the_waist` follows
  both copies of the same edge across different weaves as the hip bends.
- `dirt_follows_the_bending_cloth_at_picture_rates` compares deformed coat
  anchors with the underlying vertices during a run and crouch.
  [`mud_reprojects_with_the_cloth_at_picture_rates`](../crates/oxel-scene-render/tests/coat/motion.rs)
  measures the motion vectors of a muddy patch between two moving joints
  on the GPU, including a camera cut, a second layer picking up mud and a
  pose held for a second picture. Both tests cover 30, 60 and 144 Hz.
  Moving only a skinned panel’s local origin must change zero bytes
  of the rendered mud’s albedo.

```sh
export OXEL_FITTING="$PWD/target/seats.json"
cargo nextest run --profile sim --cargo-profile play --locked --offline -p oxel-lab --bin oxel-lab --run-ignored only clothes_fitting_poses
cargo nextest run --profile sim --cargo-profile play --locked --offline -p oxel-walker --lib --features draw --success-output immediate draw::skin::fitting
cargo run --profile play --locked --offline -p oxel-walker --features draw --example figure -- target/captures/seats --seats "$OXEL_FITTING"
```

- `oxel-walker` → `who_falls_gets_up_in_one_go` lets people fall in 16 ways at 30, 60 and 144 Hz. They have to be on their feet within seven seconds, with each part of getting up done once, no limb through the ground or past its joint, and never with straight knees and the head down. `who_falls_into_water_of_any_depth_comes_up_and_stays_up` does it in nine depths of water, where they lay under the surface for ever, and `who_falls_on_a_deck_that_speeds_up_gets_up_and_goes_with_it` on a deck that gains 3 m/s each second.
- `oxel-walker` → `limbs_sink_into_mud_and_snow_and_get_out_again` measures how deep the knees go into deep mud and snow, and that rock stops them. They used to lie on top of mud and got up clean, which `person_knees_get_muddy_after_kneeling` in `oxel-lab` weighs. `who_leans_on_a_wall_while_getting_up_stays_up` gives somebody who is just back on their boots the small push of a wall in each tick, which used to throw them down again each time, and a real blow, which still does.
- `oxel-walker` → `whoever_a_current_sweeps_away_does_not_bob_up_and_down` counts falls in five currents that take people off their feet, and asks that they work their way out to the side when the player steers there. They stood up at once and fell again, two to three times a second. `person/current` in `oxel-validation` counts them too. `whoever_steers_out_of_a_current_gets_up_on_the_bank` follows them until they stand on dry ground: in shallow water they stayed on all fours for ever. `who_falls_on_a_pier_over_a_river_gets_up` checks that water under planks neither keeps them down nor lets them swim there, also on a raft and on planks that are 20 cm under.
- `oxel-walker` → `a_blow_and_the_resulting_slide_balance_the_ground_impulse` adds up impulse and moment from a shove until the legs take over, on the ground and with the hands and chest on a deck beside it. The deck used to bear nothing of what holds the hips up if any limb touched the ground. `a_deck_and_the_ground_share_what_holds_the_hips` does the sum for one limb on each. `thin_snow_over_mud_ends_where_the_snow_does` checks where a limb stops, `who_stands_up_low_or_rolls_in_haste_gets_up_too` turns the parameters to their ends, and `a_save_with_nonsense_about_getting_up_is_refused` spoils a save. `a_prediction_waits_for_the_host_to_finish_the_fall` also takes a picture of a fall after somebody was already up again in the prediction.
- `oxel-lab` → `whoever_presses_run_in_mud_runs` measures each second of a run and a sprint through the mud lane of the Grounds. The walker judged what a metre costs by the short steps of the start, and the pace followed that judgement, so a run fell to 0.56 m/s in its second second and a sprint swung between 3.5 and 1.3 m/s. Now the ground is charged per step (`gait::covers`), and they find their pace over a few steps (`Tires::learns`). It now goes on for 40 seconds: when their breath ran out and they changed to a walk, one step that went in deeper made them slow down by a quarter for two seconds.
- `oxel-walker` → `who_walks_on_while_getting_up_does_not_sink_to_the_knees` holds the stick through four falls. They set off without the double support of a first step, and dropped by 25 cm onto the foot in front, twice.
- `oxel-walker` → `a_walk_can_start_in_any_direction` starts in 16 directions from a stand, and in four after falls in 16 directions. Whoever had to turn round lifted the outer foot first, which then had to go round the leg that they stood on, and the hips dropped by 20 to 45 cm.
- `oxel-walker` → `whoever_follows_a_host_out_of_a_fall_does_not_drop` lets a player in a shared world follow the host through four falls and walk on.
- `oxel-lab` → `a_deck_over_mud_sounds_like_planks` walks over a deck that lies above mud. Boots took the ground below the deck for what they stand on, so dry planks sucked at every step.

# Driving guards

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-lab | `the_pickup_lands_among_the_spruces`, `a_flying_splinter_stays_finite` | Land a pickup on the Divide slope at six speeds from 15 to 30 m/s and six rates from 20 to 240 Hz. Each landing must put a tyre on the ground and break wood free. Check the pickup, wheels and moving links at every step, then repeat the 60 Hz impact that once sent a splinter spinning out of control. |
| oxel-plants | `a_broken_stump_can_unwind` | Let an uprooted spruce stump unwind in flight with an intact or a torn joint. At both 1/480 and 1/1920 s, bending and motion relative to the centre of mass must use no more than the energy stored at release. |
| oxel-lab | `the_broken_spruce_stays_near_the_impact` | Land on the Divide at 18 m/s and 30 Hz. Over the next 0.4 s each severed link must stay within 14.4 m of the start, accounting for the local origin of each piece. |
| oxel-plants | `a_taut_cable_cannot_launch_a_log` | Check the energy of a sawn pine held by cables at both ends. A trial that failed to settle used to give it the whole of the last pull, even when its motion had not answered it. |
| oxel-plants | `thin_stumps_stay_in_the_ground` | A pickup breaking a young tree may lever the stump out at a corner, but it must stay within a metre. Counting the splinters as sound wood put the broken end inside the chassis and drove the stump out of the ground. |
| oxel-plants | `snapping_a_birch_does_not_launch_the_pieces` | Drive the pickup through a 100 mm birch at 70 km/h at 30, 60 and 240 Hz. Check the energy gained in a tick and the speed of each piece including spin. Taking a blow twice sent a 4.5 kg piece away at 134 m/s. Letting a joint yield without keeping the permanent bend stored 36 kJ in it and tore the wood. |
| oxel-plants | `a_wheel_cannot_give_more_than_it_loses` | Hit a severed tip with a tyre in three starting positions. Include the energy of any initial compression. The pair must gain no energy and the caller must retain control of the tyre position. |
| oxel-plants | `late_wheel_blow`, `late_wheel_blow_on_one_piece`, `two_wheels_keep_their_own_impulse_times`, `guest_timing_survives_cancelling_blows` | Compare a split collision with explicit half steps. A late blow moves the wheel only for the remaining time. Check translation, rotation and the impulses passed to each wheel, including blows that cancel. |
| oxel-vehicle | `the_pickup_breathes_behind_the_headlamp_and_a_splash_drains` | On level ground 0.84 m of water and a brief wave leave it running at 30, 60 and 144 Hz. |
| oxel-vehicle | `the_local_waterline_floods_the_inlet_then_the_starter_recovers` | Only water at the moving inlet fills the air box. Repeated waves interrupt the drain. |
| oxel-ground | `it_drains_after_a_rescue_even_with_the_brake_held` | With the brakes held on dry level ground the rescued pickup drains and restarts at 30, 60 and 144 Hz. |
| oxel-vehicle | `a_sudden_load_releases_the_converter_before_the_engine_stalls` | When spinning tyres take hold under a limited pedal, the converter releases and the box finds first. |
| oxel-vehicle | `braking_digs_with_the_square_of_skid_between_the_samples` | Through 74% skid, doubling skid on loose sand displaces four times as much soil under a road tyre. |
| oxel-validation | `tyre/braked-to-a-stop-on-dry-sand` | Match drag and sinkage from light braking through the wedge a nearly locked tyre pushes at 94% skid (Smith and Turnage, table II). |
| oxel-ground | `a_groove_and_a_lug_sweep_the_same_distance` | Alternating the load between tread blocks leaves one pass per patch length in both cells at 30, 60 and 144 Hz. |
| oxel-ground | `a_trace_of_a_pass_does_not_remould_the_whole_bed` | A trace of rolled distance in a rut leaves friction near its fresh value. A full pass gives the same plate response as later passes. |
| oxel-validation | `rates/drive-on-sand`, `tyre/passes-on-dry-sand` | Keep airborne sand and density within the step-rate bands while matching the loss of pull and towing resistance on return passes. |
| oxel-server | `a_reply_that_arrives_twice_ends_once` | Read a reply to its end in order. Quinn gives a late second copy out again to a read without order, which failed the exchange and panicked in a debug build. |
| oxel-server | `both_ends_hear_at_once_that_the_other_left` | Wait until the farewell has left. Without it a host kept the seat, and a player waited, for a minute. |
| oxel-validation | `fenders/against-a-wall`, `fenders/full-throttle` | Clods thrown metres over the roof. Judge the third highest piece, because one pebble in millions decides the highest. |
| oxel-validation | `rates/*` | Compare means of four drives per tick length. Two drives a hair apart leave clouds 3% apart at any tick length, and a single pair missed the 5% limit in 7 of 18 starts. |
| oxel-ground | `a_nearly_locked_wheel_digs_itself_into_sand` | At 30, 60 and 144 Hz, match absolute depth at 94% skid in the same sand and under the same load as the braking rig. |
| oxel-ground | `a_brake_digs_little_until_the_wheel_nearly_locks` | At 30, 60 and 144 Hz check actual skid within one point at 0 and 20%. Compare the highway tyre at 20, 45 and 71% skid with the measured extra sinkage at 94%. |
| oxel-vehicle | `road_automatics_shift_earlier_for_keys_but_honour_a_full_trigger` | First upshift of the pickup, sedan and six-wheeler with both inputs. |
| oxel-lab | `the_dashboard_explains_a_flooded_pickup_and_its_restart` | Submerge the inlet at the slipway, see the warning, recover, see the drain and check the engine stays off while draining. |
| oxel-vehicle | `a_free_machine_has_no_rider_to_hold_it`, `a_loose_motorcycle_has_nobody_to_hold_the_brake`, `the_body_moves_against_the_bike_without_steering_it_in_air` | Release a bike to either side and check its bare mass and lack of boot or lever pressure through the fall. Move the rider in flight and account for both momenta and the centre of mass at 30, 60 and 144 Hz. |
| oxel-vehicle, oxel-lab, oxel-server | `the_stand_bears_weight_only_where_its_shoe_finds_ground`, `a_locked_stand_is_not_enough_to_step_off_a_rolling_bike`, `the_rider_lowers_the_stand_before_leaving`, `a_parked_bike_keeps_its_support_and_an_old_rig_still_opens`, `an_empty_motorcycle_needs_its_stand_after_a_restart` | Time the hinge, measure the reaction under the shoe on firm and yielding beds, take away its support and check the fall. Reopen a parked rig and mount again. |
| oxel-vehicle | `no_support_over_a_missing_heel_or_collapsed_snow`, `a_paddling_rider_resumes_on_the_same_foot` | Cut a trench under a loaded heel. Let fresh snow collapse under the side stand. Resume a saved stride and compare the continuing ride step by step. |
| oxel-server, oxel-lab | `a_server_dismount_waits_for_the_stop_and_the_stand`, `a_remote_bike_shows_the_stand_moving_before_the_seat_empties` | Ask to leave a moving bike. Keep the driver in the picture while braking and lowering the stand, then release the seat. |
| oxel-lab | `a_motorcycle_rider_rises_to_cross_rocks_and_kerbs` | Ride the Grounds 10 cm step, rock and wheel stop at 18 km/h. Measure rise before contact, speed through both wheels and travel beyond the obstacle at 30, 60 and 144 Hz. |
| oxel-vehicle | `the_rider_takes_the_weight_across_before_stepping_off` | Park from either boot or just after mounting, on level ground and across a slope of 10% either way. The rider lets the bike down until the stand bears, and it remains there after release. |
| oxel-vehicle | `a_rider_steps_off_on_a_bank_too_steep_for_the_stand` | Stop on the way up a bank of 31 degrees and ask to get off. |
| oxel-vehicle | `a_bike_that_was_parked_rests_on_its_stand_across_a_slope` | One that an older save or a map put there upright rests on its stand, also where the ground falls 5% to the stand or 10% to the other side. |
| oxel-vehicle | `whoever_gets_off_at_once_leaves_the_stand_down` | Somebody gets on a parked bike and off again after 0 s, one step, 0.1 s and 0.5 s. They wait until the stand is down again, and the bike keeps standing without them. |
| oxel-vehicle | `a_parked_bike_holds_its_rear_wheel_alone` | Push a parked bike along. The front wheel turns, as nobody holds the lever, and the rear one is held by the gear. |
| oxel-lab | `the_walker_takes_hold_after_stepping_off_the_motorcycle`, `a_walker_can_pick_up_the_bike_after_letting_go_in_motion` | Step off, take the bars with the grab key, push, let go in motion and pick the bike up again. Check both hands and the parked bike's travel in the playing field. |
| oxel-ground, oxel-lab | `a_fast_tread_keeps_the_direction_of_the_thrown_mud`, `the_displayed_tread_follows_the_wheel_through_a_full_turn` | At ±120 rad/s, compare the wheel, the mud and an interpolated view of the steering fork. Keep the same direction even when sampling farther apart than half a revolution. |
| oxel-lab | `one_press_picks_the_motorcycle_up_from_anywhere_at_30_hz`, `…_at_60_hz`, `…_at_144_hz` | Lay a motorcycle down at eight headings and start from eight places around it, 1.8 and 2.9 m away and facing any way. It lies on the right at 60 Hz and on the left at the other two. One press of the key, and it has to stand upright in their hands. |
| oxel-lab | `it_comes_up_on_slopes_of_8_degrees`, `…_of_16_degrees`, `…_of_22_degrees`, `a_kerb_under_it_or_in_the_way_does_not_matter` | Lift it from either side at four headings on each slope. Where no stand holds they have to keep hold of it upright. On level ground a wheel stop lies under the saddle, across it, under their feet or on their way round. |
| oxel-lab | `the_key_picks_up_the_motorcycle_and_not_the_wheel_stop` | The player's picture: a motorcycle lies across a wheel stop, and they stand at the stop. The key took hold of that, and they knelt there with both hands on it for good. |
| oxel-lab | `one_press_picks_the_motorcycle_up_from_thirty_random_starts` | Any heading, either side, the bar turned either way, and they start up to 2.8 m away. All 30 have to end with the bike on its stand and the hands free. It used to come up in 5 of them. |
| oxel-lab | `one_press_picks_it_up_from_right_beside_it` | Start 0.9 and 1.1 m from what lies there, at 24 places all round. It has to stand within 14 s. They took the way round for shorter than it was and turned back behind the wheel. It used to come up from 8 of them. |
| oxel-lab | `a_motorcycle_on_its_back_comes_up_too` | It lies on its bars and its saddle. They push it over onto its side first and then lift it, at 30, 60 and 144 Hz. |
| oxel-walker, oxel-lab | `whatever_a_tyre_stands_against_the_hands_have_a_push_to_choose`, `a_kerb_behind_its_tyres_does_no_harm` | A tyre against the side of a kerb gave a least push above the greatest one, and that ended the game. |
| oxel-lab | `a_parked_motorcycle_is_pushed_from_any_spot`, `whoever_parks_a_motorcycle_finds_it_standing` | Start in front of a parked bike, behind it and on both sides, take hold, and push it 1.5 m. Then take one by the bars and put it back onto its stand on four grounds. From the front they brushed the end of the bar and knocked it over. |
| oxel-server, oxel-lab | `on_a_host_a_rider_comes_ashore_with_the_motorcycle`, `a_motorcycle_on_its_side_keeps_nobody_out_of_the_pickup` | R brings a sunk bike ashore with its rider. Who was told to lift a bike first may still get into another vehicle. |
| oxel-lab | `a_bank_under_the_stand_does_not_throw_a_motorcycle` | Put a bike down with its stand 2, 4 or 6 cm inside a bank of loose or hard dirt, at 30, 60 and 144 Hz. It may not come up faster than 0.8 m/s. The ground threw the stand out of it at up to 7 m/s, and the bike against whoever had got off. |
| oxel-lab, oxel-server | `whoever_gets_off_leaves_it_standing_on_up_to_8_degrees`, `whoever_gets_off_on_a_steep_slope_lays_it_down_at_worst`, `on_a_host_a_rider_gets_off_on_any_slope` | Ride up, brake and ask to get off at nine headings on each ground, at 30, 60 and 144 Hz and with the bar turned. Somebody looks at it 14 s later, when two of 45 may still have it in their hands. Up to 8° it stands by itself, and on 13° and 19° it stands or has been laid down and the game said why. Nobody stays in the saddle and nobody is knocked down by it. It used to fall in 26 of 45. Later a boot that caught the bike left a hole where the stand goes down, and it fell in 5 of 45: they roll it on to other ground now. |
| oxel-server | `on_a_host_a_rider_gets_off_where_there_is_room` | Ask a host to get off with a crate or 2.5 m of water to the left of the bike. They have to come off it to the right. The host put them down on the side they prefer, whatever was there. |
| oxel-server, oxel-lab | `on_a_host_nobody_gets_off_into_a_crate`, `a_rider_with_no_room_to_get_off_rides_on` | Ask a host to get off between two crates that leave 60 cm on each side. They have to come off over one end and stand in the open. With the ends closed as well they stay in the saddle and read why, and the client no longer asks. Once they ride on, that answer is gone, so that the next wish gets its own. The host put them into a crate. |
| oxel-server | `on_a_host_whoever_lies_under_a_motorcycle_gets_out_by_key` | Ask for the key that gets them out while the client still asks for the saddle, as it does for a moment after a fall. The host answered the second and dropped the first. |
| oxel-walker | `only_a_hand_that_is_on_it_pushes_a_thing_up` | Lay somebody down with their arms at their sides and hold a plate 28 cm over their chest. No hand may push it from over there. They did, as soon as an arm was long enough. |
| oxel-walker | `a_hand_that_points_away_pushes_nothing` | Hold a plate 14 cm over both wrists. With the hands hanging down no arm may push it, and with the palms up both have to push with more than 50 N. They pushed with a palm that was not there. |
| oxel-lab | `who_lies_under_the_motorcycle_gets_free`, `…_again`, `…_once_more`, `who_lies_under_the_motorcycle_on_dirt_gets_free`, `…_again`, `who_lies_under_the_motorcycle_on_sand_gets_free`, `who_lies_under_a_crate_or_a_log_gets_free` | Drop a motorcycle on somebody who lies on firm ground, dirt or sand, 60 times at random, and a crate and a log 9 times each. All have to be on their feet within 26 s, and eight of ten within 13 s. 18 of the 60 lay under it for good. |
| oxel-lab | `r_puts_whoever_lies_under_something_on_their_feet_beside_it` | The last resort. Ask for R with a log or a motorcycle on top of them. They stand beside it and do not fall again. |
| oxel-lab | `a_lift_is_a_squat_with_a_straight_back` | Follow the joints from the first pull until the bike is upright, from either side at 30, 60 and 144 Hz. The hips stay 44 cm and the knees 20 cm off the ground, no hand comes lower than 8 cm, and the back bends by less than 25°. They go down to it with the legs, and from the grip to upright it takes 2.8 to 5 s. |
| oxel-lab, oxel-server | `a_motorcycle_in_deep_water_comes_ashore`, `on_a_host_a_motorcycle_comes_out_of_deep_water` | Lay a bike in 3 m of water and ask for it, alone and on a host, there with either key. It has to stand on dry ground. Where somebody could lift it, it stays and the game says so. |
| oxel-server | `on_a_host_a_dropped_motorcycle_is_picked_up_after_asking_for_its_saddle` | Ask for the saddle of a bike that lies on its side, then press the key to pick it up. The client took itself for the rider and could do neither. |
| oxel-lab | `a_parked_motorcycle_stays_on_rolled_gravel`, `…_on_dirt`, `…_on_loose_gravel`, `…_on_a_slight_slope`, `nobody_leaves_a_motorcycle_that_sinks_into_sand` | Lift it from either side at 30, 60 and 144 Hz, let them park it and wait 12 s. It may not move by 8 cm or fall. In sand they may also keep hold of it. The shoe went 10 cm into dirt, and they let go as soon as it touched. |
| oxel-scene-render | `the_plate_under_the_stand_is_drawn_where_it_bears` | Put the drawn stand down on a parked bike and measure its lowest 2 mm against the shoe that bears. |
| oxel-lab | `the_front_tyre_sprays_the_fork_and_the_engine_case` | Spin two wet treads over a dry surface. Measure the mud shed, in flight and caught by parts of the motorcycle. |
| oxel-lab | `the_pegs_carry_the_mud_on_the_riders_boots_and_coat`, `the_motorcycle_tread_throws_clods_while_the_jacket_dries` | Weigh muddy clothes and the frame, compare with a visitor, spin the real tread and dry the jacket. |
| oxel-lab | `the_motorcycle_and_its_rider_keep_their_own_mud_when_dismounting` | Run the real wheels and rider through wet soil. Measure layer depth and mass, then step to dry ground and check that the clothes still carry the load. |
| oxel-lab | `a_side_blow_that_rolls_the_frame_out_from_under_the_rider_ejects_them`, `the_falling_pelvis_keeps_its_speed_across_the_saddle` | Check a rolling blow at speed and a crash during a slide across the seat. Compare the initial speed of the fall with the last stroke of the hips. |
| oxel-vehicle, oxel-lab, oxel-server | `a_released_rider_and_the_machine_share_the_impact_impulse`, `the_rider_leaves_the_motorcycle_once_in_the_playing_field`, `a_crash_releases_the_drawn_rider_with_their_incoming_velocity`, `emergency_braking_and_a_kerb_are_not_a_crash`, `the_host_hands_an_ejected_seat_to_the_falling_person_once` | Apply an off-centre blow, account for momentum and compare the exact last visible pose with the one passed to the fall. Check braking, a bump and a late message asking for the same seat. |
| oxel-lab, oxel-walker, oxel-scene-render | `a_walker_lifts_the_near_bar_to_pick_up_a_motorcycle`, `a_walker_turns_and_pushes_the_bike_in_both_directions`, `a_walker_cannot_hold_the_bar_from_the_ground_or_from_another_vehicle`, `a_walker_who_cannot_get_to_the_bar_gives_up`, `the_host_and_the_drawn_motorcycle_share_seat_bars_and_pegs` | Take hold from the ground on either side, lift, park, push forwards and backwards and steer. Check the contact points against the model at five steering angles. |
| oxel-server | `a_server_walker_pushes_only_their_own_bike_and_releases_it_on_disconnect` | Walk the parked bike across level ground, show both handholds to a peer and let go when the driver leaves. |
| oxel-lab | `the_motorcycle_walks_out_of_wheelspin_in_the_mud_lane` | Hold the brake in the unrolled mud of the Grounds. Release and pull away. The rider works with both boots and the frame stays within 18° of vertical. |
| oxel-lab | `the_motorcycle_turns_off_the_rolled_apron_onto_dry_dirt` | Turn both ways over the boundary between packed gravel and the dirt trough, reverse the lean and brake. Check bank and distance at 30, 60 and 144 Hz. |
| oxel-vehicle, oxel-ground | `a_sliding_motorcycle_ploughs_with_its_guards_and_footrests`, `the_motorcycle_ploughs_mud_under_the_frame_in_a_slide` | Drop a bike at 9 m/s. Check friction work, direction and bearing widths, then measure the actual rut and displaced soil after one second at 30, 60 and 144 Hz. |
| oxel-ground | `the_motorcycle_starts_on_the_grounds_gravel_and_reverses_on_dirt`, `the_motorcycle_can_hold_a_bend_on_deformable_dirt`, `the_motorcycle_rider_walks_a_spinning_rear_out_of_a_rut` | Measure pull away over packed gravel and boot propulsion over dirt. Hold a bend at 8 and 15 m/s, with gas that holds the speed and with a spinning rear wheel. Check progress, both boots and bank in an 11 cm rut in wet mud. |
| oxel-vehicle | `one_clutch_and_throttle_for_keys_pad_and_a_second_press`, `the_twin_pulls_from_the_first_metre_to_a_hundred`, `a_firm_bar_press_rolls_in_and_changes_sides` | Compare full throttle after a second press with a fresh trigger in every help setting. Measure first gear, first upshift and time to 100 km/h. Measure entry and reversal rates and the bank reached after half a second on asphalt, gravel and dirt. |
| oxel-vehicle | `set_a_foot_uphill_before_turning_on_a_bank` | Start uphill across 12 and 18% grades to either side. |
| oxel-vehicle | `the_rider_passes_each_press_and_release_to_the_motor`, `a_slope_cannot_press_the_brake_for_the_player` | Single presses and releases at 30, 60, 144 and 240 Hz reach the engine immediately, including with the brake held. Rolling back with both controls released leaves the brakes free. |
| oxel-vehicle | `a_shift_opens_the_clutch_and_leaves_the_throttle_alone` | The engine gets each movement of the hand even when the clutch opens during a gear change. |
| oxel-vehicle | `a_saved_rider_remembers_the_landing` | A version 11 rider in the air remembers the landing spot after loading and saving again in version 12. |
| oxel-vehicle | `an_old_lever_reading_cannot_press_the_pedal` | Loading the hand lever and hill hold in a version 11 save clears the old readings before somebody rides. Both old and new rows reject a bad brake setting. |
| oxel-vehicle | `a_turn_under_full_drive_begins_on_the_requested_side` | Hold full throttle, then steer either way after half, one or two seconds on gravel and dirt. Check heading, speed and both hands. |
| oxel-vehicle | `an_inside_boot_carries_its_share_when_the_rear_steps_out`, `straight_away_across_a_grade_with_the_throttle_wide_open` | In both directions the boot stays out through at least nine tenths of a slow turn and bears on the ground. A full pull across a grade reaches 30 km/h without a fall. |
| oxel-vehicle | `only_a_rising_wheelie_calls_for_the_rear_pedal`, `an_open_clutch_or_a_boot_off_the_peg_precludes_the_pedal` | At each substep a catch needs the right boot on its peg, a pull at the rear and a rising, airborne front. Half throttle on the road, a gravel start, a slow bend and a slide leave the pedal free. |
| oxel-vehicle | `turning_a_motionless_wheel_in_air_moves_the_frame_the_other_way` | Turning a fork with no wheel spin still gives a reaction at the frame and conserves both momenta. |
| oxel-vehicle | `zero_lock_stiffness_and_drift_remain_finite` | A rider with no steering lock, leg stiffness or permitted drift chooses finite commands at rest, at a walk and at speed. |
| oxel-vehicle | `the_throttle_is_the_players_alone` | 36 random rides at each of 30, 60 and 144 Hz over asphalt, gravel, dirt and mud with slopes, wheelspin and wheelies. A player found that the rider closed the throttle for them. Half a second after each change of the key or the gear the engine gets what was asked. |
| oxel-vehicle | `a_full_turn_goes_to_the_requested_side_and_stays_on_its_tyres` | Hold full steering at 8 to 35 km/h on asphalt, gravel and dirt, to both sides at three rates. The inside leg pushed against the lean they had asked for: at 15 km/h on dirt the bike came round by 59° to the wrong side, and at 20 km/h on a road it fell over in every ride. |
| oxel-vehicle | `a_fast_rear_wheel_cannot_close_the_throttle` | The engine got no fuel once the rear wheel turned faster than the top speed on a road, also where it only spun. Spin the rear wheel at 54 m/s in sixth gear at 32 m/s: the throttle opens as fast as the wrist turns. |
| oxel-vehicle | `the_inside_foot_is_out_in_slow_bends_and_catches_slides` | 36 random bends at walking pace to 15 km/h at each rate, half of them with bursts of full throttle. The inside boot is out in 90% of the bend and nothing goes down. |
| oxel-vehicle | `at_a_stand_one_boot_stays_where_it_is` | A leg jerked off the ground for ever after the stand was folded. 36 random stops and stands with riders from 1.65 to 1.90 m at each rate: over ten seconds one boot stays within 1 cm, the other on its peg, and the lean within half a degree. |
| oxel-vehicle | `a_short_rider_goes_over_to_one_boot_and_stays_there` | Riders of 1.50 to 1.62 m fell over at most stands. Their boots do not reach the ground on both sides, and as soon as one sank in by a centimetre they changed to the other. 36 random stands at each rate: they stay on one side and up for eight seconds. |
| oxel-vehicle | `backing_up_takes_a_long_push_from_a_boot_that_stands` | 36 random walks back at each rate. The soles are tracked in world coordinates: a boot that stands does not slide except in wet mud, and the machine goes on from it by a real stride. |
| oxel-vehicle | `nobody_goes_over_the_front_or_off_in_a_small_jump` | 36 random ramps of 0.3 to 0.8 m at 22 to 47 km/h at each rate, on asphalt, gravel and dirt. The gear box changed down in the middle of the ramp and the rider leaned ahead as the tail came up, so that the bike went over its front wheel. The gear stays and the nose comes down no steeper than 52°. One landing in 36 may tear the bars from their hands. Slides afterwards count elsewhere. |
| oxel-vehicle | `a_rider_of_an_older_save_rides_on` | Open the layout of version 10, which had other places for the rider, and pull away. |
| oxel-vehicle | `the_tip_over_switch_waits_for_the_bike_to_lie_down` | Hold 70° in a jump in either direction. Check ignition in the air, on first contact and after lying down at 30, 60 and 144 Hz. |
| oxel-vehicle | `a_powered_bend_balances_on_the_shoulder_of_both_tyres`, `a_high_lean_keeps_enough_grip_to_drive_and_straighten`, `measured_turns_lean_further_on_a_road_than_in_loose_soil`, `grip_runs_out_before_the_ignition_in_a_washout` | Ride into a bend at 12 and 20 m/s. Check both wheel loads, drive and ignition. Fit a circle to the path on asphalt, gravel, sand and mud, then compare the bank with the angle from speed and radius at three rates. |
| oxel-vehicle, oxel-scene-render | `locking_both_wheels_keeps_one_foot_down_across_a_slope`, `braking_both_wheels_from_road_speed_ends_on_one_boot`, `braking_on_both_wheels_brings_the_boot_smoothly_to_the_road` | Apply both brakes on the flat and on a 12% crossfall in each direction. Bound the speed of each boot in the actual pose and keep the chosen foot planted at three rates. |
| oxel-vehicle | `a_rock_on_a_new_way_is_seen_in_time` | Ride at 10 m/s until the rider has looked 5 m ahead, then turn by 17° onto a way with a rock 3 m in front of the wheel, at 30, 60 and 144 Hz. They have to see it in the next step. They looked only beyond what they had seen of the old way. |
| oxel-vehicle | `a_rock_beside_the_way_is_seen_in_a_slide` | Ride at 10 m/s past a rock that is 60 cm beside the way, then slide half a metre towards it without turning, at 30, 60 and 144 Hz. The rider has to see it before the wheel is there. They looked again only after a turn. |
| oxel-vehicle | `a_boot_over_a_hole_keeps_no_bend`, `only_a_ready_inside_boot_can_keep_the_bend` | Lighten the fork in a slow bend with the inside leg stretched out. Over flat ground the rider means to keep the bank. Over a hole beside the tyres they do not, and neither over a ditch of 18 cm, which is too deep for that knee and ankle. A leg out over nothing counted as support. |
| oxel-lab | `a_short_rider_leans_further_onto_the_ball_of_the_boot`, `a_remote_bike_sets_the_lower_boot_on_the_ground_without_digging` | Change the height on foot, mount the motorcycle and stop. Compare the bank and the height of the lower ankle at 1.60 m and 1.92 m. Reconstruct a visitor from an ordinary server pose without disturbing the terrain. |
| oxel-vehicle, oxel-ground | `a_moving_dab_rubs_the_soil_in_the_direction_of_travel`, `a_sliding_sole_pushes_sand_out_in_front_and_can_throw_it`, `the_heel_can_join_the_ball_of_a_supporting_boot` | Check slip work even under propulsion, penetration and a heel joining an existing forefoot print. Push sand forwards and backwards with the boot at 1 and 5 m/s. Check the heap and the flight of grains with soil and water conserved at three rates. |
| oxel-server | `a_late_joiner_sees_the_riders_boot_beside_the_tyres` | Stop a motorcycle on dirt and compare the host's imprints with the running client, a new arrival and the reopened world. |
| oxel-scene-render | `the_visible_boot_bears_where_the_rider_puts_it`, `a_boot_cannot_press_the_road_from_the_air` | Check every loaded frame on level ground and over a 12 cm depression. Riders from 1.50 to 2.05 m must reach both bars and put the ball of the boot on the actual contact point when stopped to either side. |
| oxel-vehicle | `a_supporting_boot_supplies_its_shape_and_the_same_load` | Walk the motorcycle backwards at 30, 60 and 144 Hz. Check the outline, lug grooves and fitted size, including the previous boot dimensions. Require exactly the same reaction and motion on ground that only reads the impulse. |
| oxel-vehicle | `a_short_press_takes_the_motorcycle_towards_the_requested_side` | Ask for 10 to 100% steer on asphalt and dirt from rest to 52 m/s, including coasting and accelerating through walking speed. Check bank, lateral travel and the direction of the total momentum after half a second at 30, 60 and 144 Hz. Bound the outward heading and time to recover, and require a minimum peak roll rate from 5 m/s up. |
| oxel-vehicle | `braking_from_a_ten_degree_bend_keeps_the_frame_off_the_road`, `a_straight_stop_keeps_the_whole_lever_on_every_step`, `the_lever_comes_all_the_way_back_on_when_upright`, `a_bump_in_a_straight_stop_cannot_ease_the_lever` | Brake from a bend that the rider made, both ways at 30, 60 and 144 Hz. The frame stays off the road. In a straight stop they pull the whole lever on each of 720 steps, over a bump as well, and again once they are upright, also across a slope of 30°. With the whole lever in a bend of 10° only 12 of 54 stayed up. |
| oxel-vehicle | `the_clutch_does_not_skid_the_rear_tyre_into_a_fast_turn` | On a light stick at 40 to 52 m/s, re-engage from idle. Keep rear skid below 15% and turn the way asked. |
| oxel-vehicle | `walking_back_uses_the_requested_side_and_so_does_the_supporting_boot` | Stop on either foot, then back the rear axle towards the requested side. |
| oxel-vehicle | `the_rider_picks_up_the_old_lean_when_changing_sides` | A quick change of side reverses both the lean and the bend on asphalt and dirt. |
| oxel-vehicle | `a_turn_in_the_air_exchanges_spin_but_does_not_change_course` | A steering request does not push the bike sideways during a jump. |
| oxel-vehicle | `rider_and_motorcycle_keep_their_combined_spin_during_a_jump` | In the air the rider can roll the motorcycle only by taking the opposite angular momentum. |
| oxel-scene-render | `the_rider_looks_into_the_bend_while_pressing_the_inside_bar` | Gaze and shoulders lead the turn while both hands stay on the grips. |
| oxel-lab | `keys_and_the_stick_steer_the_motorcycle_into_the_requested_bend` | In the dirt lane a keyboard turn and a gamepad turn produce the requested lean and heading. |
| oxel-vehicle | `each_tyre_option_has_its_own_cuts` | On every vehicle the five options disagree on where the high and low parts are, even after allowing a change of depth. |
| oxel-vehicle | `the_fleet_prints_its_own_rubber_with_the_mounted_direction` | Check every tyre against the pickup and verify the angular direction of each pair. |
| oxel-ground | `the_fitted_rings_line_up_with_their_prints_in_soil` | Roll the fleet and boat trailer rings into soil and correlate the stored relief with the rubber at 30, 60 and 144 Hz. |
| oxel-ground | `a_leaning_motorcycle_prints_only_the_loaded_strip` | Neither the unloaded shoulder nor the point below the hub takes the load. |
| oxel-ground | `packed_grooves_cannot_stamp_the_clean_pattern` | A clogged tyre leaves a mark without its clean relief. |
| oxel-ground | `rolling_lugs_repeat_at_the_tyre_pitch_and_full_slip_scrapes_a_groove` | Check the pitch of the rolling print and the continuous groove under full slip. |
| oxel-lab | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT` | With Pillow, look out through each of 24 sidewalls. A reversed surface blocks the lane. Also inspect each rim, inboard face and loaded tread. Repeat with `--rain` in a second directory for the wet coat. |
| oxel-scene-render | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT --spare` | The roof spare on the six-wheeler has its own skin. From a point in the rubber looking up the camera sees sky. |
| oxel-scene-render | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT --bed-spare` | Look up through the pickup's spare. The bed and cab keep their own finishes. Repeat with `--rain` to include the film on the tyre. |
| oxel-scene-render | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT --trailer` | Look through both ends of the trailer's road tyres and jockey wheel. Compare each view with one just past the wall, including the dark vehicle next door. Repeat with `--rain`. Inspect the hub and the whole trailer at two distances. |
| oxel-scene-render | `the_same_road_dirt_fills_more_of_the_shallower_grooves` | Spread dirt on one half of the pickup wheel. Switching between highway and mud tyres keeps the displaced volume and changes the share of packed grooves. |
| oxel-scene-render | `the_loaded_tread_meets_the_ground_without_moving_the_rim` | Let each vehicle settle on a level road, project the drawn wheels onto their supports and check clearance to 2 mm. |
| oxel-plants | `fronds_above_the_bud_push_a_passing_cab`, `a_frond_follows_the_car_then_recovers_or_breaks_at_the_stalk`, `the_pickup_carries_a_frond_with_it_without_touching_the_trunk` | A cab that misses the trunk receives a matching reaction, a wide pass receives none. The tip drags and springs back, a broken stalk falls the same way at 30, 60 and 144 Hz. |
| oxel-vehicle | `an_engine_revs_against_the_brakes` | Gas and brake are two pedals: the engine revs up and the car stays. |
| oxel-vehicle | `the_pedal_back_brakes_the_rear_axle_and_then_reverses` | On the move it holds the rear axle alone, and near a stand it is the reverse gear. |
| oxel-vehicle | `an_engine_without_a_driver_stops_and_starts_again` | Every engine of the fleet runs down once nobody runs it, and starts within three seconds. |
| oxel-lab | `the_wheel_zooms_out_of_a_craft_and_back` | One step beyond the whole field of view leaves the cab, and one nearer than the window goes in. |
| oxel-lab | `the_wheel_zooms_both_ways_while_running`, `the_pad_zooms_both_ways_while_running` | With either Shift and W held, or with the running button and stick, zoom both ways. A sideways swipe alone leaves the camera where it is. |
| oxel-lab | `both_pedals_work_at_once` | W with S is gas against the rear brake, and W with Space gas against all of them. |

## On foot

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-lab | `the_playground_opens_on_foot_at_every_station` | Every start is on foot, outside all the solids. All the models and their hulls load. Twelve boards can move. |
| oxel-lab | `the_solids_agree_with_the_signs`, `the_stones_are_measured_from_centre_to_centre` | Clear width and headroom, even beside the signs. Six ramp angles and the 1.33 m spacing between staggered stones. |
| oxel-lab | `the_run_ups_are_level_and_use_the_ground_on_the_sign`, `the_slippery_patch_has_its_own_friction_under_a_boot` | Real soils before the ramps and the surface friction passed on to the walker. |
| oxel-bodies | `a_box_keeps_the_height_of_its_underside` | The surface known to boots also has the right underside for a head to pass below. |
| oxel-lab | `a_walker_goes_up_over_a_landing_and_down_the_other_flight`, `somebody_walking_towards_a_low_beam_stoops_in_time`, `under_a_ceiling_the_head_stays_low_until_it_is_clear` | Climb and descend the garden stairs, stoop without a key at 1.65 m, release Q inside a 1.38 m tunnel and stand up outside. |
| oxel-lab | `space_and_a_step_forward_mount_a_waist_high_ledge` | One jump against a 0.95 m ledge puts both feet on top. |
| oxel-walker | `a_hand_and_the_ledge_get_opposite_impulses`, `hands_need_a_free_palm_and_a_lip_in_reach` | Account for support before the first boot lands at 30, 60 and 144 Hz. No hand force when both hands are occupied, the surface is slick or the wall too high. |
| oxel-camera, oxel-lab | `a_thin_overhead_bar_does_not_pull_in_the_camera_while_walls_and_roofs_do`, `the_chase_camera_ignores_the_clearance_bar_and_respects_walls_and_roofs` | Walk on foot and drive under the 2.03 m clearance bar (and a vehicle gantry) without pulling the chase camera in, while keeping the eye on the player's side of a wall and clear under a tunnel roof with elapsed-time easing at 30, 60 and 144 Hz. |
| oxel-walker | `weight_goes_back_and_towards_the_foot_that_will_swing`, `a_step_aside_or_back_begins_above_the_belt` | Direction of pressure under both boots before the first step, and trunk response within two pictures. |
| oxel-walker | `a_runner_brakes_over_the_plant_and_turns_only_once`, `the_stride_can_turn_with_full_hands_and_on_a_grade` | Head, shoulders and hips in order, braking contacts, hip drop, balance, hand holds and a single turn even when a stick wavers at 180°. |
| oxel-server | `the_host_and_prediction_agree_on_the_first_wading_step`, `a_run_mode_occupies_one_checked_byte` | Enter and leave deep mud on a distance run, then sprint with a missed release. Compare input, velocity and position with the host at 30, 60 and 144 Hz. Try all 256 values of the mode byte. |
| oxel-lab | `holding_run_is_a_distance_pace_and_a_second_press_sprints` | Hold the run button, double press, release and check the actual speed and dashboard at 30, 60 and 144 Hz. |
| oxel-walker | `a_burst_costs_distance_and_cannot_last_a_minute`, `a_distance_run_gives_way_to_a_jog`, `a_descent_does_not_grant_another_sprint` | Integrate distance above critical speed, compare loaded and unloaded runs, and measure the burst, prolonged effort and recovery at all three rates. |
| oxel-walker | `a_restart_keeps_pace_and_the_second_press`, `an_old_run_uses_the_new_default_pace_but_keeps_tuning`, `a_saved_distance_run_needs_only_one_speed_limit` | Carry effort and the run gesture across saves and migrate the former defaults without overwriting custom settings. |
| oxel-walker | `a_spoiled_fall_does_not_open` | Spoil the support, heading, effort, side or shock of a saved fall, one at a time. None of these rows may open, and the sound one has to. Shortening the code once lost all five checks. |
| oxel-walker | `a_deck_that_is_gone_bothers_nobody_who_lies_there` | Somebody lies under a deck, and another one without boxes has its place in a second chart. Looking for its top or for what is over them must not ask how far away it is, which stops the game. Shortening the code once lost both checks. |
| oxel-walker | `a_sprinter_drives_the_arms_and_changes_foot_strike`, `a_weary_runner_drops_the_shoulders_and_keeps_breathing` | Measure arm and knee travel, head motion, lean, boot pitch, cadence, flight and posture under load in the rendered skeleton. |
| oxel-walker | `sprint_stop_and_reversal_cover_human_distances`, `preparing_the_step_does_not_slow_the_controls` | [Measured sprint, stop and modified 505](../crates/oxel-walker/README.md#starts-stops-and-turns), plus times to 50% and 90% from the change in input. |
| oxel-server | `a_nearby_rider_keeps_the_pose_that_left_the_seat`, `eight_nearby_falls_fit_the_view_and_distant_joints_go_away`, `a_walker_picture_has_complete_joints_and_unit_turns` | The host keeps all 19 world pivots nearby and omits them at distance. One view fits eight falling walkers. Reject partial limbs and malformed rotations, keep both grips for someone leading a motorcycle. |
| oxel-server | `a_view_cannot_pair_unequal_joint_counts`, `a_quarter_turn_keeps_the_length_of_the_limbs` | Never match a grip to a limb. Interpolate the body through a quarter turn and check every socket. |
| oxel-lab | `a_falling_neighbour_keeps_their_hips_and_shoulders_above_the_floor`, `a_neighbour_moves_continuously_into_and_out_of_a_fall` | Draw the fallen body on the floor at the host height. Crossing a support change costs no pelvis jump and never starts a spectator simulation. |
| oxel-lab, oxel-walker | `a_falling_neighbour_or_owner_is_released_only_once`, `a_prediction_waits_for_the_host_to_finish_the_fall` | One ejection on receipt of the first falling picture. A local swimmer waits for authoritative support while the link is fresh. |
| oxel-walker | `intending_to_reverse_in_the_air_must_wait_for_the_ground`, `a_sideways_shove_calls_for_the_near_foot` | The head can turn in a jump. The foot needs support. A step, a nudge and a fall are three different recoveries. |

## Wind and water

The [recording list](../crates/oxel-audio/recordings/NOTICES.md) gives the source and interval of each take.

- `gusts_and_water_keep_the_colour_and_rhythm_of_the_field_recordings` measures the centre of spectral power and variation in successive 125 ms levels against the wind, brook and river takes. Rain on a pond must sound brighter than the river.
- `each_join_preserves_the_old_wave_then_follows_a_different_section` checks both ends of the two-second overlaps on every recording.
- `field_recordings_join_without_allocating_in_playback` runs all layers through their first overlaps on the audio thread.
- `depth_and_speed_choose_the_water_at_each_patch` checks quiet water, a brook, a deep current, rapids and falling water.
- `a_turn_exchanges_windward_and_lee_ears_and_a_cab_shields_both` checks 5, 16 and 32 m/s from either side. The near ear has a 1 to 4 dB advantage, a little more at high frequencies. Closed glass shields both ears.
- `a_single_patch_at_the_side_reaches_both_ears` checks a single lateral source such as a brook or reeds. The far ear hears it and total power is preserved.
- `the_first_gust_has_no_sharp_click` checks for a two-millisecond snap in the windward ear as the wind rises.
- `a_wall_shelters_the_ear_but_its_own_body_does_not` checks a crossing, a miss and an endpoint inside a solid.

### Boots in water

- In [the lab](../games/lab/src/sound/tests/boots.rs),
  `each_water_sound_follows_its_sole_through_the_surface` follows the
  two soles at 30, 60 and 144 Hz. Check position, speed and time of each
  crossing, submerged strides, early splash on a jump, quiet standing
  and reading a tick twice. `a_submerged_sole_does_not_break_the_surface_on_toe_off`
  guards the 40 cm walk. Formerly every toe-off played a withdrawal,
  even under water. In the walker, `the_sole_crosses_at_the_same_instant_at_each_step_rate`
  drives a boot both ways through a sloping waterline with stationary
  hips over dry ground. It checks position, relative velocity and time within
  the substep. `a_level_sole_crosses_the_shore_once_each_way` slides a
  sole across the edge and steps over it into 3 and 20 cm at all three
  rates. Check entry and exit separately, including a level sole with
  zero vertical speed. The mixer delays both the impact and returning drops.
  `a_submerged_step_keeps_the_bed_material` separates a muffled sand or
  asphalt strike from the burst at the surface.
  Set `OXEL_LISTEN` to an existing directory and run the ignored
  `boots_in_water` for stereo walks, runs and landings with the physical
  walker, water solver and device mixer. Compare the dry walk with
  1, 10, 40 and 100 cm over the same asphalt. Check that a puddle has
  sharper peaks and more high-frequency energy than knee-deep water.
- `boot_recordings_reach_silence_at_both_ends` checks levels, length,
  quiet cuts and bank size. `a_foot_uses_every_take_before_repeating_one`
  guards the sequence across refills.
- `a_larger_faster_foot_sends_more_water_up_and_it_takes_longer_to_return`
  checks pressure, depth and the return time in the local gravity.
  `the_drops_arrive_after_a_quiet_gap_even_at_a_distance` follows both
  bursts through a half-second propagation delay without allocating,
  then checks that a scene cut clears pending drops.

### Mud underfoot and under load

- In [the lab](../games/lab/src/sound/tests/mud.rs),
  `releasing_a_stuck_sole_sounds_once` counts one release per loaded
  sole lifted at 30, 60 and 144 Hz. Previously a sole left a 37 mm
  hole silently. A second read of the same tick must stay quiet.
  The ignored `walking_and_driving_through_mud` writes stereo captures
  to `OXEL_LISTEN`. Compare compact and sticky ground, a flooded path,
  a run, spinning tyres and a pickup reaching pavement.
- `a_sliding_crate_keeps_sounding_after_the_impact`,
  `a_fallen_walker_scrapes_the_ground_only_during_the_slide` and
  `a_toppled_bike_has_scrapes_without_its_tyres` isolate motion over
  the bed. Before, all three were silent outside the initial collision.
  `a_fairing_scrapes_by_distance_with_prints_hidden` drives one measured
  patch the same distance at three update rates with drawing off.
- `a_deep_seal_pulls_harder_until_it_floods` checks release strength,
  air entry and spatter against displaced volume and free water.
  `a_wheel_pulls_once_on_leaving_and_never_just_on_stopping` compares
  every output sample at 30, 60 and 144 Hz. The former continuous
  tyre noise ended on loss of load.
  `recorded_soil_has_separate_quiet_ended_takes` checks bank sizes,
  levels, individual lengths and quiet cuts.

### Motorcycle pressure and final drive

- In `oxel-machine-sound`, `the_twin_reads_its_gear_and_crank_from_the_driveline`
  checks the production bike and pickup. The bike used to select the
  simulated bank. `the_twin_at_idle_has_a_270_degree_gap_then_450`
  checks the two unequal gaps in the pressure at the exhaust.
  `the_two_recorded_ranges_are_sorted_and_never_repeat_a_grain`
  includes the pull and coast of both engines.
  `a_twin_keeps_turning_through_a_change_of_load_and_gear` compares
  every sample through an open and closed throttle at 30, 60 and 144 Hz,
  including a change of indicated gear at fixed crank speed. The engine
  callback must allocate nothing.
- `a_spinning_chain_a_slipping_clutch_and_a_rolling_tyre_are_independent`
  separates spin, slip and rolling speed and checks continuous pressure
  across repeated control updates. `recorded_running_gear_has_a_quiet_overlap`
  checks the cuts, sizes and levels in `oxel-audio`.
- Run the [twin example](../crates/oxel-machine-sound/examples/twin.rs)
  with an output directory for both vehicles, following the same controls
  from rest through shifts and a lift. Compare the crank and load log to
  the close microphone, the rider's seat and the stationary pass.

### Water beyond the driver

- In [catchment](../crates/oxel-ground/tests/catchment.rs),
  `rain_reaches_an_unvisited_lake_before_the_player` compares the rise 2 km
  away with two successive station readings. Reading twice and loading the
  lake must each leave that total unchanged. `station_rain_spills_over_a_distant_sill`
  checks that the rising lake wakes a dry receiver without a visit.
  `a_live_spring_takes_each_station_reading_once` advances the sky twice
  by half an hour between the normal staggered turns of the ground.
  `a_light_shower_ends_before_the_next_weather_turn` checks station
  rain below the usual 0.01 mm weather update threshold.
- `a_one_tick_storm_delivers_its_whole_footprint` ends the storm before the
  next quarter-second exchange on rock. Its volume is the rate times 729 m²
  times the elapsed step. `rain_lies_evenly_on_a_slope_around_the_wheels` and
  `a_tile_that_waits_for_its_turn_loses_nothing` guard that permeable soil and
  snow keep rain coupled with infiltration and heat on their quarter-second
  turn. `the_same_storm_has_one_volume_with_a_separate_camera` checks the moving
  footprint across cameras through both rain and snow.
  `a_level_pool_collects_a_tapered_shower_without_starting_a_wave` checks
  the area integral over mixed pitches and the work of the face solver.
- `a_lake_two_km_away_receives_rain_once_even_on_arrival` and
  `a_spring_feeds_its_neighbour_before_a_player_arrives` count the external
  supply at 30, 60 and 144 Hz. `a_spring_resumes_on_the_same_rows_after_a_save`
  splits the interval across a checkpoint.
- `pass_a_filled_lake_in_both_directions_at_300_metres_per_second` checks
  every column for a level jump or an invented current through all four
  pitches. `a_tile_gives_back_flow_load_and_ice_after_a_flood` also checks both
  components of momentum, suspended sediment, ice and its cold content.
- In [reach](../crates/oxel-ground/tests/reach.rs),
  `a_steady_river_carries_silt_across_three_changes_of_pitch` checks
  discharge along a periodic channel and follows a pulse of silt for one
  circuit. `a_breach_one_km_from_the_gauge` (ignored, long) compares the
  first 5 cm rise with an all-fine reference. The arrival tolerance is 10%
  and the volume tolerance is 0.1%. Run with
  `RAYON_NUM_THREADS=8 cargo test --profile play -p oxel-ground --test reach a_breach_one_km_from_the_gauge -- --ignored --nocapture`.

### Water leaving a vehicle

- `drops_and_trickles_start_and_stop_in_silence` checks the ends, levels,
  duration and size of both banks. `recorded_water_uses_the_water_control_and_allocates_nothing`
  switches takes, mutes the water and counts allocations in playback.
- [Water on the bodywork](../games/lab/src/sound/runoff.rs) has five checks.
  `size_and_elapsed_discharge_set_the_drops` compares releases in batches
  of a quarter second and at 30, 60 and 144 Hz, from single drops to mist.
  `a_stream_never_repeats_the_same_take_twice_running` checks variation.
  `a_release_is_heard_once_and_fades_on_dry_ground` checks a pause, the
  fall, stereo direction and the end of the sound.
  `crossing_a_ford_keeps_the_same_rhythm_at_each_step_rate` dates each
  join in a continuous wash. `the_same_water_reaches_the_listener_at_each_step_rate`
  compares energy and the loudest sample at 30, 60 and 144 Hz. The change
  from 9 to 11 drops per second must cost less than 3 dB at the transition
  from individual impacts to runs of water.
- Set `OXEL_LISTEN` to an existing directory and run the ignored
  `pickup_leaving_the_ford` from the lab. The pickup accelerates for
  five seconds on Lake, brakes for ten, then switches off for five.
  The pickup must ford the water and finish upright on dry ground.
  The chase camera stays above the bank and moves in from 6.5 to 3.3 m
  after key-off. The crank must come to rest before the clip ends.
  From seconds 12 to 15 the water and impacts together must be at least
  16 dB below idle. The test saves the drive, the surrounding sounds,
  isolated tracks and a table of discharges, hits and levels.

## Sound around obstacles

- `a_river_surrounds_a_near_ear_and_shrinks_in_the_distance` checks near and far stereo spread and partial cover on one bank.
- `a_wide_bank_keeps_separate_sound_in_each_ear_across_joins` checks the correlation between ears for twice the length of the river recording.
- `a_doorway_covers_part_of_the_head_and_probes_follow_elapsed_time` checks five probes, a paused clock and the 100 ms interval.
- `a_solid_screen_costs_twelve_db_and_passes_low_notes` checks the full-cover 800 Hz filter and intermediate attenuation.
- `a_wall_dulls_the_middle_blip_and_the_last_one_is_clear_again` compares the same walk with and without a wall through the pickup mixer and automatic level control.
- `a_ridge_and_a_body_screen_the_same_sound` checks a terrain ridge, an open path and a rotated rigid body.

# Water guards

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-hydro | `a_current_only_loads_chunks_the_sediment_reaches` | Clean water crossing a seam leaves the receiving chunk without sediment storage. A real load crosses, with water and sediment conserved. |
| oxel-hydro | `a_clean_seam_between_loaded_chunks_needs_no_cargo` | Sediment inside four chunks leaves the shared faces free of load records while clean water crosses. |
| oxel-ground | `only_a_nearby_ripple_needs_the_finer_grid` | A 1 cm ripple needs finer cells nearby and can widen at 80 m without losing water. |
| oxel-ground | `surfaced_air_does_not_launch_a_wave` | Bubbles leave their air in the water. Visible foam gets a turn without launching a new wave or changing depth or velocity. |
| oxel-ground | `pressure_on_a_seam_is_integrated_once_per_face` | A body at a chunk boundary gets the same impulse and moment in one advance or four. Each face needs one ownership check for all its hydraulic substeps. |
| oxel-ground | `floats_alone_need_no_vehicle_pressure_search` | A float without a vehicle needs no ownership search. A vehicle alongside gets its exact share of the pressure across a tile boundary. |
| oxel-ground | `a_distant_pool_can_rest_at_an_invisible_turn` | A half-millimetre lean still runs nearby and rests at 40 m after the same elapsed time at two step sizes. A centimetre rise keeps running. Depth and horizontal momentum stay in each column. |
| oxel-ground | `landing_on_dry_sand_does_not_pump_the_aquifer`, `a_cut_into_the_water_table_seeps_at_the_rate_of_sand` | Drop a pickup nose first at 14 m/s onto a beach 985 mm above the water table. A rut should stay dry. Cut 20 mm below the table and check the first inflow against the conductivity of clean sand. Both conserve water at 30, 60 and 144 Hz. |
| oxel-ground | `a_boot_with_no_measured_sinkage_still_presses_sand` | Apply the pressure of a rider’s boot with no prescribed penetration. It must still leave a print. |
| oxel-bodies | `a_wall_that_stands_for_good_holds_back_a_wave` | A step of 40 cm runs at a cast block on the edge of a quay. It is thrown back. No water rises inside the block or reaches the yard behind it. Nobody touches the block before: it takes its place in the water asleep. |
| oxel-bodies | `a_film_behind_a_wall_does_not_draw_the_lake_up` | 4 mm on the yard do not raise the level at which the block displaces the lake. The lake stays within 2 mm and the film does not grow. `together/breached-dam` in `oxel-validation` holds the other end: the shallow water that runs down a dam carries a raft at its own level. |
| oxel-bodies | `a_block_that_is_put_away_leaves_no_hole` | A world that drops a body far from everybody fills its place up to the water around, with the same volume that it displaced. |
| oxel-bodies | `a_block_that_goes_and_comes_back_leaves_the_lake_as_it_was`, `a_crate_that_floats_goes_and_comes_back_too` | The world puts a body away and lays it again, one of a quay, and one that fell in and floats. Water fills the place and goes again. No wave runs either time, and in the end there is as much as before. |
| oxel-ground | `a_body_that_goes_from_wide_cells_leaves_its_place_free` | The world puts a body away while the lake is there in wider cells that are half yard. Their mean does not tell how much belongs in the place, so it stays free, also when somebody drives by, and the body finds it again. |
| oxel-bodies | `a_ditch_that_fills_far_away_stops_at_the_wall_too` | The same ditch as below, with nobody near, so that the water moves in wide cells. Also one that is a single cell wide. |
| oxel-bodies | `a_ditch_that_fills_later_stops_at_the_wall_across_it` | Water rises in a ditch and meets a wall of 8 m between its corners, which stay dry. Behind the wall it stays dry. |
| oxel-bodies | `a_dry_wall_lets_its_tiles_rest` | Waves run along a shore, and a wall stands dry in the same tile. When everybody has gone, that tile stays in wide cells. The wall refined it again and again to look for water. |
| oxel-ground | `a_saved_wall_keeps_its_place_until_all_of_it_has_come` | Pieces of a saved wall come back one after another. The water stays out of the places of those to come, and each finds its own room already made. |
| oxel-ground | `a_car_beside_a_saved_wall_takes_no_place_of_what_is_to_come` | A car is parked at the wall of a saved lake. The places of pieces that come later stay theirs until all have come. |
| oxel-ground | `two_bodies_do_not_find_the_same_place`, `what_is_left_of_a_place_keeps_its_level`, `water_waits_for_ground_that_is_not_there` | What is kept of a cell goes to the first body that asks, and the rest of it stays at its level. Water that a wall gives back to ground that is not in memory comes with that ground. |
| oxel-ground | `a_preview_knows_what_stands_in_a_film_and_on_a_settled_bed` | The preview of a saved tile keeps what stood in a film there, and counts the level of what is displaced from the bed as it is now. |
| oxel-bodies | `a_block_that_somebody_ran_into_still_rests` | A push wakes a block of the quay. It still counts as resting, so a world can put it away, and it takes no more water. |
| oxel-bodies | `a_block_that_is_led_and_stops_is_no_wall` | Lead a block out into the harbour and stop it. It displaces the water there, and none is taken out as for a wall that stands for good. |
| oxel-bodies | `a_wall_keeps_its_place_in_the_water_when_everybody_goes` | An observer swings from 2 m to 26 m, so that the tile under a block changes its detail. The block displaces the same water throughout. |
| oxel-ground | `water_beside_a_wall_comes_back_level` | With `--features store`. A tile with a wall in the water comes back from a save. The lake is level and has the same volume, first in the preview and then in the exact ground. |
| oxel-ground | `a_world_opens_with_the_water_level_at_its_walls` | With `--features store`. Open a saved world anew, with the tile at a wall in three levels of detail. No body has claimed its place yet. That tile is read in full before the first tick. |
| oxel-ground | `a_world_opens_with_the_water_level_at_its_walls` | With `--features store`. A boat gets its place after the world has opened, and wakes the tile at a wall. That is read in full too, until time goes on. |
| oxel-ground | `an_older_record_with_water_may_have_a_wall_in_it` | With `--features store`. A record without the displaced volume still opens, and counts as one with a wall if it has water. A new one says whether there is any. A wrong volume is refused. |
| oxel-ground | `follow_films_matches_edge_scan_across_seams_and_walls` | Compares bit-mask film propagation across open seams and walled boxes against a direct edge scan. |
| oxel-ground | `trace_rolling_waits_for_a_tenth_millimetre_before_asking_the_bank` | Sub-0.1 mm bed-load scour accumulates across steps and LOD changes, queues fine-indexed `Bank::judge` checks at the same elapsed time at 30, 60 and 144 Hz (scaling with `far` away from players and vehicles) without waking standing cohesive banks or sub-repose sand, and disturbs loose lips above repose directly. |
| oxel-ground-render | `saturated_sand_keeps_one_sheen_across_its_grains` | Look across clean sand with full pores and a water table 12 cm below. At two distances check the spread of roughness and the absence of a free surface. |
| oxel-ground-render | `dry_triangles_do_not_make_a_second_wet_edge` | Check an oblique sand bank for glossy dry triangles and a second layer of gloss under water. `beach_wet_band_stays_dark_and_dries_over_time` checks the film left by a receding wave. |
| oxel-ground-render | `rain_fills_the_road_texture_before_it_mirrors` | Compare a 55 µm film, half a millimetre and a full millimetre of rain on asphalt. Water in the gaps between grains must leave the wet road visible. |
| oxel-ground-render | `a_drained_edge_does_not_stand_in_white_foam` | Draw the same three layers of foam in a 20 mm wash and in the film of 0.3 mm it leaves on the bank. Check that the white rafts break up. |
| oxel-hydro | `foam_floats_on_a_shallow_wash_until_it_drains` | Follow foam in 4, 9 and 11 mm of water and on dry sand at 30, 60 and 144 Hz. Only dry cells should lose the entire raft. |
| oxel-ground-render | `foam_fades_across_a_cell_without_a_step` | Between two steps in a patch of ageing foam, measure changes across individual cell boundaries and the transition to the second map. |
| oxel-ground-render | `still_water_has_no_unresolved_waves_even_in_a_puddle` | Look into 6 mm and 1.4 m of calm water from 3 and 100 m. The bed must stay behind the surface, with no slope or hidden ripple variance. |
| oxel-ground-render | `a_distant_shallow_sheet_stays_in_front_of_its_bed` | Move and turn past a 12 cm shallow sheet from 50 to 450 m at road height with a dry screen standing in it; verify `centre_depth` preserves planar bed depth across steep grazing gradients without burying shallow water or averaging foreground silhouette depth with the distant bed. |
| oxel-lab | `the_flooded_strip_stays_visible_between_pixel_rows` | Look across the flooded strip on the Grounds from 109, 139 and 145 m. As the camera turns through one pixel, the strip must stay visible and narrow with both single-sample and resolved opaque depth. |
| oxel-ground-render | `wind_bends_a_reflection_only_once` | On a level pond with a 4.6 m/s wind, the mirror takes its slope from the wave field only once. |
| oxel-ground-render | `a_close_coloured_wall_stays_vivid_over_rippled_water` | Reflect a red wall and a low hull against blue sky. Both must keep their colour on rough water. Repeat with the natural material in a 10 m/s wind. |
| oxel-ground-render | `a_submerged_bed_keeps_rock_and_soil_texture_through_clear_water` | Follow the refracted view past the edge of the picture. Compare colour and contrast with the visible part of the same bed, first over bare rock and then over a mix of gravel and sand. |
| oxel-ground-render | `style_bed_blends_minerals_smoothly_across_ties` | Sweep through two, three and four equal mineral shares. Check the change in colour, roughness, surface normal and occlusion between adjacent samples. |
| oxel-ground-render | `half_res_mirrors_match_full_res` | Compare full and half resolution on still and flowing water. Add a 4 m/s wind without changing the current and check that it changes the reflections in both modes. |
| oxel-ground-render | `full_water_does_not_allocate_half_mirrors`, `half_mirrors_must_fit_the_whole_padded_binding` | At 97 × 55, switch half-resolution reflections on and off and check when their maps exist. The padded copy must fit both GPU buffer limits, including at the 128 MiB boundary. |
| oxel-ground-render | `a_smooth_curve_has_no_steps_at_triangle_edges` | Check the slope of resolved depth across a curved panel for seams between nearly tangent faces. |
| oxel-path | `half_res_indirect_preserves_contact_shade_and_hard_shadows`, `python3 tools/lab/cloth.py <lab> <folder>` | Keep sun and shadow on a shallow fold and resolve a true foreground seam. At the Lake, mark the four-sample draw and count cloth pixels it makes over 25% brighter than an independent 64-sample reference while standing, walking and running. |
| oxel-path | `crown_shadows_settle_without_blurring_solids_or_smearing_motion` | A perforated leaf keeps the same holes when it transmits light. With no direct sun on a white floor, a grey leaf passing half as much light as it reflects returns one quarter of the incident light. Tripling transmission still leaves room for reflection. A hole fourteen metres overhead must pass at least 98% of the open sky. |
| oxel-path | `each_pixel_and_picture_has_noise_of_its_own` | A grid on cliffs and flashing soil in the woods with DLSS Ray Reconstruction. With a level and a tilted normal, the noise of one picture has nothing in common with that of its neighbours up to 14 pixels away, nor with the next picture. |
| oxel-path | `odd_row_rail_does_not_leak_background_indirect_light`, `half_res_indirect_preserves_contact_shade_and_hard_shadows` | A single pixel of ground between blades sees the open sky even if every half-resolution receiver misses it. A rail keeps its own light and the floor under a low shelf stays below 15% of open sky. |
| oxel-ground-render | `a_small_still_pool_has_one_level_surface`, `a_cutaway_looks_through_the_side_of_the_pool`, `a_flat_tank_has_one_continuous_section` | Two shallow bowls show a single level surface without froth. An unbroken cut through a tank ends at its floor and a submerged mark stays on the line of sight. |
| oxel-ground-render | `a_rounded_sill_cannot_grow_a_tooth_of_water`, `a_section_stops_at_the_other_side_of_the_tank` | A rounded post cannot deepen the visible column below a sill. Five more metres of air behind a tank leave the marker the same colour. |
| oxel-ground-render | `a_tank_wall_does_not_tilt_the_floor` | At two viewing angles trace refracted rays above the flat part of a 90 cm deep tank, right up to the wall. They should reach the floor within 5 mm of its true height. |
| oxel-ground-render | `mud_reaches_the_last_cell_of_a_spill` | A red marker shows above the flume. Its muddy side remains opaque right up to the drop. |
| oxel-ground-render | `a_spill_crosses_the_air_in_profile` | Water launched from a ledge forms a continuous sheet. Both outer edges and a view from behind the sheet show the exposed wall. |
| oxel-lab | [Water cameras](../tools/lab/water.py) | Run `uv run --with pillow tools/lab/water.py target/play/oxel-lab` at High. Check three views of the pickup at the Lake for dashes in the reflected sill, then look up at the Hall spill for speckles in the shadow of the crest. |
| oxel-ground-render | `a_falling_sheet_has_moving_detail_down_its_face`, `the_lip_of_a_drop_does_not_tilt_the_pool_below` | Eddies vary down a three-metre spill and travel with the water. The faces at its foot keep their own slopes. |
| oxel-ground-render | `a_wake_cannot_stand_up_in_a_puddle`, `rain_raises_small_rings_instead_of_pits` | A wake breaks at the shallow-water limit and gives dry ground no lift. In rain at 15 mm/h check the distribution of the slopes on the surface. |
| oxel-ground-render | `a_turn_keeps_the_shore_at_both_edges` | Through five angles a strip of trunks stays reflected at both sides of the picture. The outer eight columns retain at least 85% of the land signal in a nearby strip, on both still and rippled water. |
| oxel-ground-render | `depth_stays_continuous_where_two_faces_meet` | Look almost along a panel that bends sharply. At three angles the depth on the two sides of a pixel boundary must meet even though the slope changes there. |
| oxel-ground-render | `an_airborne_marker_cannot_appear_in_the_bed`, `a_thin_rail_has_a_thin_reflection` | At three viewing angles an airborne marker casts no false image onto the bed. A narrow rail and both its projecting ends appear at their mirror positions without stretching down the reflected wall. |
| oxel-ground-render | `a_submerged_mark_appears_once_at_snells_angle`, `a_reflected_ramp_has_no_stripes_of_sky`, `a_depth_lookup_crosses_a_texel_centre_smoothly` | From three angles a submerged stripe lies only between its optically projected edges. Both a flat and a corrugated ramp keep the sky out at grazing angles. Looking up depth on a plane stays continuous through each texel centre. |
| oxel-ground-render | `a_trough_keeps_the_reflection_of_the_shore`, `a_rough_reflection_averages_a_distant_shore` | Turn the reflected cone across the horizon and the edge of the picture. A broad cone should average the stripes on a wall 40 m away and fade smoothly out of view. |
| oxel-ground-render | `a_card_behind_the_camera_shows_in_paint_and_glass` | Reflect a moving red card behind the eye, then a fence with gaps narrower than a pixel. Opaque wheelhouse glass must show rail and sky in the same pixel via the compute mirror pass, and transparent panes and paint must reflect the card. |
| oxel-ground-render | `a_mirror_sees_both_needles_and_the_gaps`, `a_mirror_sees_grass_until_its_tile_goes` | Trace into an off-screen green cutout over red sky and a patch of grass behind the eye through the deferred compute mirror pass. Remove each and check the reflection clears on the same draw. |
| oxel-ground-render | `a_mirror_sees_the_bark_change_at_its_height` | Reflect one face of a trunk, 4 m high, with green bark below 6 m and blue bark above. Every column of the mirror goes over at the same height. The whole face used to take the bark at one of its corners. The same for trees 0.8 and 1.25 times as tall as their shape, for one that leans and for one that bends at a joint. |
| oxel-ground-render | `a_rough_reflection_fades_across_the_bumper` | Aim a rough mirror across the low edge of a bumper. Half the reflection should remain at the edge, without a sudden cut to sky. |
| oxel-ground-render | `water_and_paint_mirror_the_clouds_overhead`, `the_sky_turns_over_by_time` | Compare cloud cover and edge detail in the direct sky with a mirror, polished paint and rough paint in three directions. Look for horizontal and vertical cuts across wet varnish and sharp corners in a magnified image of a cloud. Move the camera and compare the last frame with a fresh sky. Check refresh at 30, 60 and 144 Hz. |
| oxel-ground-render | `the_light_does_not_jump_while_all_of_the_ground_is_laid_again` | Lay more pieces of ground again than one picture has time for. The scene for rays stays complete, and no piece keeps its old shape for more pictures than the work needs. The whole picture used to fall back to shadow maps and flash. |
| oxel-ground-render | `pieces_that_wait_get_their_turn_among_new_ones` | As many new pieces as have a turn come in every picture. Those that wait with an older shape still get theirs, at least a quarter of all turns. |
| oxel-ground-render | `a_jump_changes_the_light_once_and_back` | All of the ground is missing at once, as after a jump to another place. Maps take over until the rays have it, with one change there and one back. |
| oxel-ground-render | `new_shapes_wait_for_their_turn_without_a_change_of_light` | More new actors than one picture builds. Those that never had a shape stay out of the scene until their turn, longest wait first, and the others keep theirs. |
| oxel-plants | `gravel_strews_graded_stones_on_shoulders_and_leaves_sand_mud_and_asphalt_bare` | Checks 32–126 mm oversize gravel grading, shoulder vs wheel-track clustering, sparse dry-dirt stones, and zero stones on asphalt, sand and mud. |
| oxel-ground | `route_verge_preserves_legacy_ground`, `rollover_verge_preserves_legacy_ground` | Sample the shoulders of the road and the rollover ramp. The terrain generated beneath old saves must match the original columns bit for bit. |
| oxel-lab | `grounds_strips_preserve_legacy_soil_and_plan_reports_no_trees`, `lake_road_shoulder_preserves_legacy_ground`, `divide_road_shoulder_strews_graded_stones` | Check the soil on the Grounds and Lake against earlier saves. Check the size and placement of loose stones along the Divide road. |
| oxel-plants | `bracken_pinnae_stay_attached_to_drawn_stem_at_all_distances` | Bend the frond in two wind directions at 0, 5 and 10 m/s. Each leaflet must stay within 1 mm of its stem. |
| oxel-ground-render | `loose_stones_sit_in_gravel_and_clear_when_ground_is_torn` | Verifies loose `Stands::Stone` instances render deterministically on gravel and clear when the ground is torn to rock. |

# Driving guards

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-vehicle | `an_engine_revs_against_the_brakes` | Gas and brake are two pedals: the engine revs up and the car stays. |
| oxel-vehicle | `the_pedal_back_brakes_the_rear_axle_and_then_reverses` | On the move it holds the rear axle alone, and near a stand it is the reverse gear. |
| oxel-vehicle | `an_engine_without_a_driver_stops_and_starts_again` | Every engine of the fleet runs down once nobody runs it, and starts within three seconds. |
| oxel-lab | `the_wheel_zooms_out_of_a_craft_and_back` | One step beyond the whole field of view leaves the cab, and one nearer than the window goes in. |
| oxel-lab | `both_pedals_work_at_once` | W with S is gas against the rear brake, and W with Space gas against all of them. |

## Desktop frame times

- `oxel-lab` → `telemetry_shows_frame_times_and_a_reset_on_small_screens` and `telemetry_button_and_key_start_a_fresh_clock_without_resetting_the_world` open the panel, click Reset and press F3.
- `oxel-lab` → `telemetry_keeps_the_tail_across_graph_wraps_and_discards_late_answers_after_reset` and `telemetry_uses_strict_budgets_and_matches_only_the_same_picture` check uneven step counts, percentiles, 1% low, strict time limits and late GPU results. `oxel-ground-render` → `live_gpu_time_spans_overlapping_passes_and_ignores_the_tail` checks the card's span when passes overlap and the readback has space left.
- `oxel-systems` → `road_speed_matches_each_uneven_frame_at_any_step_rate`, `a_single_late_step_at_road_speed_never_exhausts_poses_at_60_or_240_hz`, `resuming_after_a_window_stall_never_freezes_at_zero_blend`, `resuming_after_a_stall_keeps_the_driving_reserve` and `watch_read_at_before_speed_change_never_panics` check uneven display intervals at 60–100 km/h, single 42.43 ms late steps at 60 and 240 Hz, overloaded slow motion, zero idle reserve and post-stall resumption.
- `oxel-systems` → `the_divide_drive_keeps_moving_at_its_actual_pace` replays measured full tick costs at 60 and 144 Hz, including a 110.5 ms hitch. At most 1% of frames may differ from the actual pace by more than a fifth after warmup. `a_recorded_slow_drive_never_stands_still_between_ticks` replays two recorded drives at half and at three quarters of real time with the reserve of three speeds: no picture stands still, and the pace changes by less than 0.3 of the mean from one 60 Hz picture to the next (it was 1.0). `sustained_late_ticks_do_not_stop_the_picture_on_entry` checks movement when healthy ticks give way to sustained overload. `a_world_just_below_real_time_catches_up_after_a_stall_of_the_display` holds that at rates 0.98 and 0.95 the picture is back near the newest pose 3 s after a stall of 0.2 s. `the_motion_reserve_follows_a_change_to_slow_motion` checks recovery of the road-speed buffer after switching to 1/16 speed.
- `oxel-systems` → `the_first_ten_frames_after_a_display_stall_keep_the_driving_reserve` checks that motion resumes within 20% of the normal frame step and retains two ticks of poses after 50, 100, 250 and 500 ms display stalls. `alternating_long_frames_do_not_accumulate_playback_lag` and `ready_poses_stop_crediting_the_simulation_when_the_display_falls_behind` check sustained uneven cadence and bounded buffering during repeated stalls.
- `oxel-systems` → `a_guest_runs_after_the_owner_of_a_captured_resource` checks that guest closures see earlier updates to resources held outside the graph ports. `traffic_keeps_its_momenta_with_busy_workers` repeats the eight bodies traffic checks twenty times in one process with several worlds using the solver pool.
- `oxel-ground` → `an_open_tile_retires_submicron_runoff_without_losing_water` starts with 0.4 µm of residual runoff. The tile gives up its hydraulic stencil and retains its entire water stock at 30, 60 and 144 Hz.
- `oxel-ground` → `a_prewetted_receiver_keeps_draining_after_the_last_ice_pulse` checks two mobile film gauges after thaw. Moving the driver away preserves the transfer within 1% and keeps the fine receiving face.
- `oxel-camera` → `following_a_moving_pickup_does_not_surge_on_uneven_frames` checks linear-aim integration on uneven frames at 60–100 km/h.
- `oxel-ground-render` → `prepared_ray_style_matches_synchronous_switch`, `no_pipeline_is_made_on_the_draw_thread_after_load`, and `oxel-lab` → `every_look_builds_without_a_graphics_card`, `live_stage_builds_no_pipelines_on_draw_thread_after_load` check that background-compiled ray, shelter, actor and `oxel-path` diffuse-bounce pipelines match the synchronous switch and that zero render or compute pipelines are created on the drawing thread after loading finishes (across first draws, resizes, resets, temporal upscaling, undergrowth, distant wood streaming, feature toggles, look switches and all bounce modes).
- `oxel-ground-render` → `a_look_prepared_with_rays_applies_after_they_are_off` prepares a look with rays on, switches them off and applies it: the ray shaders come with the look instead of being compiled on the drawing thread, and the next pictures draw with them.

# Bodies guards

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-bodies | `a_coat_moves_the_balance_point_without_recutting_the_box` | A wet or muddy coat shifts a body's mass and balance point without discarding its buoyancy cuts or moving its colliders in the solver frame. |
| oxel-bodies | `a_coated_box_keeps_its_skin_when_the_solver_is_restored` | Restoring a coated body from a saved solver keeps its collision pieces aligned with the solid frame. |
| oxel-bodies | `coated_body_wheel_contacts_and_pushes_use_center_of_mass` | Verify the tyre contact speed on a coated box. A push through its new centre of mass must leave its spin unchanged. An off-centre push must turn it around that centre. |
| oxel-bodies | `contact_coat_round_trip`, `laid_coat_round_trip`, `group_coat_round_trip` | Save a sleeping 100 kg box after 60 g of mud collects on it. Raising the total to 120 g must wake the box with or without a reload. |
| oxel-bodies | `previous_v3_snapshots_decode_and_invalid_woke_load_is_rejected` | Restore single and grouped saves from version 3 and reject invalid load values in a new save. |
| oxel-bodies | `a_coat_does_not_move_a_weld_on_the_box` | Adding a coat to one welded body leaves the joint anchor and relative spacing between welded bodies unchanged. |
| oxel-bodies | `a_changing_coat_does_not_lift_a_stack` | Adding and removing an off-centre coat on a stacked upper box leaves the stack at the same height without stale contact-anchor jumps. |
| oxel-bodies | `digging_in_the_far_corner_does_not_keep_a_ball_awake` | Terrain edits in another corner of a tile leave a resting body asleep while an edit under it still updates the heightfield and drops it. |
| oxel-bodies | `dirty_vertex_rebuilds_when_incident_triangle_reaches_body_or_clears_seat` | Raise one low vertex beside an unchanged crest. Rebuild the floor when their shared triangle reaches a body or rises past its support. |
| oxel-bodies | `rotating_timber_hits_freshly_edited_ridge_in_its_sweep`, `rotating_timber_loads_neighbor_tile_across_boundary` | Spin a two-metre timber at 24 rad/s with its centre still. It must strike both a newly raised ridge in a cached tile and a wall across a tile boundary. |
| oxel-bodies | `extent_and_seat_bound_angular_sweep_about_actual_com` | Check how far the collider and its support can reach during a step, including rotation about an off-centre mass. |
| oxel-bodies | `a_stacked_box_and_zero_push_keep_sleep` | A zero impulse does not wake a sleeping stack, while a real push wakes the upper box onto fresh ground after the base is removed. |
| oxel-bodies | `a_drying_crate_rests_beside_a_moving_body` | A drying crate on wet ground settles beside an active neighbour without coat-film wakes and still responds to a real shove. |
| oxel-bodies | `a_box_on_the_bed_ignores_a_ripple_but_rises_in_a_flood` | A grounded wet sleeper ignores ripples well below its bearing margin and wakes when rising water approaches uplift. |
| oxel-bodies | `dry_sleepers_ignore_distant_swells_and_wake_for_flood_or_drain` | Dry sleepers straddling a tile boundary ignore global swells while dry, wake on flooding at 30, 60 and 144 Hz, and wet sleepers wake when a perched pool drains. |
| oxel-bodies | `wet_sleeper_with_dry_com_across_tile_boundary_stays_asleep_until_pool_drains` | Rest a box on dry ground with one leg in water in the next tile. It must stay asleep in still water and wake when the pool drains. |
| oxel-bodies | `coarsened_tile_keeps_sleeper_asleep_and_wakes_on_edit` | Coarsening or evicting a distant tile leaves a dry sleeper asleep while an excavation beneath it still wakes and drops it on return to fine detail. |

## Animal calls

- `a_live_call_reads_its_copy_away_from_the_executable` checks the Linux memory map of every prepared call and runoff sample. `a_recording_keeps_one_exact_copy` and `live_loops_play_the_same_frames_from_their_own_storage` compare the copies and engine loops byte for byte with the originals.
- `a_late_recording_leaves_the_first_step_disconnected` holds the recording loader until the first world snapshot is complete. Neither the device nor the simulation can start reading calls during the load.
- `a_live_pickup_reaches_only_the_connected_ears_after_travel` resets the mixer as a map change does and checks both sound and silence in the next world.
- `every_phrase_has_quiet_ends_and_fits_the_budget` checks the first and last samples, peak, duration and combined 5 MB ceiling of the [field recordings](../crates/oxel-audio/recordings/calls/NOTICES.md).
- `a_call_travels_to_each_ear_once_and_obstacles_quieten_it` checks propagation, stereo direction, cover and silence after the last sample.
- `changing_and_stopping_animal_calls_never_allocates` fills the callback with more voices than it can keep, changes takes and lets them die away.
- `the_sun_season_and_weather_choose_who_sings` checks dawn, noon, night, cold, winter, wind and heavy rain against the [habitat table](../games/lab/src/sound/animals/habitat.rs).
- `dated_calls_and_replies_match_at_fifteen_sixty_and_144_hz` compares five minutes of dates and takes, including duplicate reads and a different caller order. A lone chickadee at dawn sings 12–15 songs per minute on average.
- `two_neighbours_never_play_the_same_recording_over_itself` checks overlapping blackbird songs.
- `footsteps_and_an_engine_interrupt_a_phrase_and_departure_allows_another` checks silence and return. `a_disturbance_and_a_shower_do_not_move_the_song_clock` checks the same sequence at two frame rates.
- `felling_the_trees_removes_their_callers_but_leaves_the_grass` checks stable locations, grass cover and empty stands after felling.
- `a_walker_hears_calls_above_the_weather_at_both_starting_points` measures half a minute on foot on the Lake and the Divide.
- Set `OXEL_ANIMALS` to an existing directory and run the ignored `outdoor_scenes` test to save the stereo mixes, separate calls and event logs.

### Loaded tyres at a distance

- `distant_soft_tyres_carry_the_axle_load_past_the_crown` in `oxel-vehicle --test traffic` checks the rolling radius at 30, 60 and 144 Hz. The tyre used to stop compressing at the 30 mm tread crown even when the axle load called for 46 mm.

### Shared rut-wall contact width

- `shared_rut_width_is_continuous_in_load_share` in `oxel-vehicle --lib` and `rut::grazing_second_rut_wall_does_not_halve_contact_width` in `oxel-vehicle --test pickup` check that opposing rut-wall contacts partition tread width continuously by normal-load share instead of halving the dominant patch's width when a grazing second contact appears.

### Shear-driven remoulding of saturated mud

- `contact::tests::shear_remoulding_is_zero_at_rest_rate_invariant_and_continuous`, `contact::rut_tests::standing_wheel_on_saturated_mud_liquefies_nothing_while_shearing_remoulds`, `contact::rut_tests::thin_saturated_mud_keeps_whole_column_momentum_across_rates` and `contact::rut_tests::deep_creeping_saturated_mud_keeps_speed_and_books_momentum` in `oxel-ground --lib` check that saturated mud remoulds only under active shear (slip, lateral scrub and sinkage) towards the cell-averaged Prandtl undrained failure-zone depth (`c.width / sqrt(2)`, Prandtl 1920; Terzaghi 1943, section 46) over the soil's shear deformation modulus `K` (`shear_length`, Xue et al. 2022), leaves intact mud undisturbed at rest, keeps whole-column momentum on thin covers without amplifying speed on creeping deep columns, is invariant to substepping, and conserves mineral volume.
- `driving::mud_trucks::a_bogged_pickup_agrees_across_rates` (GrunclePug/oxel#128) verifies the bogged pickup across starts `0`, `1e-12`, `-CELL/3` and `+CELL/3` within 0.4 m at 30, 60 and 144 Hz. `driving::mud_trucks::pickup_lug_climb_agrees_across_rates` (GrunclePug/oxel#120) compares the mean climb of the open-lug pickup over nine starts at all three rates, and `six_driven_wheels_pull_through_on_all_terrain_tyres` that of the aired-down six-wheeler. The means must agree within 5% or twice the error that the scatter over the starts leaves, whichever is more, and every start must climb.

### Low range in saturated mud

- `cargo test -p oxel-vehicle --test traffic low_range_` compares the fuel used with the loose-ground throttle cut fitted and removed. Off, Some and Full must all let the tread clear with the reduction engaged. Full must still intervene in high range. `low_range_keeps_the_selected_countersteer` catches the throttle override accidentally switching off steering correction during a slide. Run both solvers at 30, 60 and 144 Hz.
- `cargo test -p oxel-ground --test world mud_trucks -- --nocapture` puts both trucks on 0.8 m of saturated mud with all axles driven and locked. They wait one second on the brakes in low range with full help. On a 14% grade they get eight seconds at full throttle. With all-terrain tyres only the six-wheeler should climb. Fit open mud treads and both should climb. On the flat they get three seconds at 35% throttle on mud tyres under 0.55 m of standing water. Each drive starts on a fresh bed. Compare distances at 30 and 144 Hz with 60 Hz to 5% while moving (means over nine starts for climbs sensitive to starting-rut breakout) and 0.4 m when bogged across `0`, `1e-12` and `±CELL/3` starts. Measure the last two seconds separately to catch a truck that starts well and then stalls.
- Turn on **air down for mud** in the six-wheeler’s tuning menu. Switch it off for the road. `airing_down_preserves_the_road_setup` checks all six tyres and restores a custom front pressure. The [6×6 technical sheet](https://www.scribd.com/document/428708740/Mercedes-G63-6x6) gives 0.5 bar on sand, 1.8 bar on road and a 1 m ford. [Ford](https://media.ford.com/content/dam/fordmedia/img/Ranger-e-Brochure-Ford%20Middle%20East%20Q1%202020.pdf#page=7) quotes 0.8 m at 7 km/h for the high-riding pickup. Its [off-road guide](https://www.me.ford.com/en/bhr/ownersite/discover-your-ford/everest/get-up-and-go-off-roading/) describes airing down and allowing slip to clear mud. The pressure in mud, spring rate and grade are simulation estimates. The ford ratings describe water over firm footing.

# Wheels on hard edges and wheel stops

[Grounds contact runs](../games/lab/src/maps/grounds/contact.rs) use the game's
moving bodies and terrain together, with the engine stopped. The tests measure
height and vertical speed at the centre of mass, pitch and roll about the body
axes, energy balance across suspension, deformed rubber and spinning wheels,
and independent tyre/rim clearance against the authored concrete profile.

- `the_rear_tyres_rest_on_the_concrete` checks crown height, supporting plane,
  tyre deflection at the measured load and stillness after brake release for
  the pickup, buggy and motorcycle at 30, 60 and 144 Hz.
  `a_rescue_on_a_kerb_does_not_preload_the_tyre` places the vehicle before the
  concrete is gathered. `the_braked_boat_trailer_stays_on_its_tyres` sets down
  the fixed-axle prop using its real hulls.
- `the_approach_to_the_flood_does_not_launch_the_pickup` and
  `an_unpowered_pickup_cannot_vault_off_a_wheel_stop` cross the 130 mm wheel
  stop on one or both sides at 18 and 48 km/h at 30, 60 and 144 Hz, bounded by
  [NCHRP 537, Tables 20–23](https://www.trb.org/publications/nchrp/nchrp_rpt_537.pdf#page=70)
  and energy conservation.
- `the_pickup_climbs_the_backfilled_kerb` checks the 18 km/h perpendicular
  100 mm step against the 2.5 g / 131 mm C2500 limits and the 5°, 15° and 25°
  oblique crossings at 70 and 100 km/h (with bubble collider-AABB bounds).
- `vehicles_cross_loose_and_pinched_solids_without_launching_or_phasing` checks
  pickup, buggy and motorcycle over loose blocks, stones and pinched blocks at
  48 and 80 km/h (and motorcycle pinched at 30, 60 and 144 Hz) with energy
  conservation and independent tyre/rim clearance. `oxel-bodies` →
  `obstacles::tests::mobile_mobility_matches_push_and_is_symmetric` and
  `multi_vehicle_advance_and_push_stays_causal` verify symmetry, impulse-response
  consistency, and multi-vehicle causality of constrained mobile obstacles.
- `oxel-vehicle` → `rigid::contact::tests::a_rim_clears_a_face_that_came_to_rest`
  checks that the rim clears the distance a surface travels during a tick.
  Using only the final speed of a log that hit the ground let the rim
  sink into the wood while the log came to rest.
- `oxel-bodies` → `traffic::a_felled_pine_carries_the_wheel_at_any_rate` cuts a
  pine in the forest and lets it settle. The motorcycle and pickup approach
  under steady throttle, including a 60° approach from rest. A wheel must
  bear on the stem and climb over it. The stem axis must stay outside the
  frame and the wheels. The closest approaches at 30 and 240 Hz must agree
  within the tyre's static deflection.
  A fallen stem used to see each wheel as a ball fixed to the chassis at
  ride height. The fork could move the real wheel right through the stem.
- `oxel-bodies` → `traffic::a_vehicle_put_down_on_a_log_does_not_launch`
  puts a pickup and motorcycle down across a pine at 30, 60 and 240 Hz.
  The rise and kinetic energy together must cost no more than lifting
  the vehicle by the diameter of the stem. Clearing an old overlap in
  one wheel step used to throw the pickup tens of metres into the air.
- `oxel-plants` → `forest::a_pine_falls_onto_a_parked_pickup` fells a pine
  across the cab at 30, 60 and 240 Hz. The pickup must wake up and the
  axis of the stem must stay above the body reference. The parked pickup
  used to sleep through the fall once its own solver took the contact.
- `oxel-lab` → `the_car_park_takes_no_steps_after_settling` gives the Lake
  car park six seconds to settle and counts steps for another second.
  Fixed wheel stops woke the sedan and buggy whenever a loose body was
  anywhere in the batch. The trailer and rocks beside the six-wheeler
  woke it even at rest. `oxel-bodies` → `a_parked_vehicle_wakes_only_for_motion_in_reach`
  checks that motion farther away leaves a parked vehicle alone and that
  a push from another wheel counts in the same tick.
- `vehicles_enter_water_and_banks_without_launching` checks pickup, buggy and
  motorcycle entering the flooded strip, Lake slipway and sandy bank (plus
  motorcycle on the flooded strip at 48 and 80 km/h across 30, 60 and 144 Hz)
  against water contact, energy conservation and launch bounds.
- `oxel_scene_render::coat` → `the_track_below_a_kerb_cannot_pull_the_tread_through_it`
  executes the tread and coat shader on a raised plane over a valid track map,
  on a two-plane road/edge intersection and at the metal rim.
  `oxel_scene_render::vehicle` → `rubber_clears_a_kerb_while_the_tyre_unloads` checks
  that an unloading tyre keeps its support plane for the renderer.
- Ignored sweep `maps::grounds::contact::table` (`--run-ignored only`) tests
  pickup, buggy and motorcycle × all six Grounds wheel stops, step, loose/pinched
  solids, flooded strip and Lake slip/bank × 5–100 km/h × 30/60/144 Hz.

- `oxel-vehicle` → `a_wheel_in_the_air_runs_down` lays all six vehicles on the roof and the side with their wheels at 30 rad/s and the drive let go, at 30, 60 and 144 Hz. Every wheel has to stand within half a minute, because its bearings, seals and pads drag (`Mount::drags`, in N m). Without a tyre on the ground nothing took their spin before, so they turned for ever. On the ground that drag is part of the rolling loss of the tyre and does not count twice.
- `oxel-vehicle` → `rigs_that_an_older_build_saved_still_open` opens a pickup and a motorcycle that build 6f62e4c07 saved. A new field for the drag of the bearings had moved everything behind it, and shared worlds with a vehicle in them no longer opened.
- `oxel-ground` → `vehicles_beside_a_loose_body_take_turns` puts a body that gives way into a world with three trucks far apart, and asks that one thread steps them. Workers shared its clock and its list of pushes: one truck saw it at the moment of another, and an answer that was thrown away had pushed it already.
# Panel knocks isolated from tyre impulses

- `solid::tests::body_solid_impulse_excludes_wheel_hits_while_total_keeps_both` and `debris::solid_tests::simultaneous_wheel_strikes_leave_body_solid_impulse_unchanged` in `oxel-ground --lib`, plus `sound::contacts::tests::wheel_impulses_do_not_change_panel_knocks_or_stone_mass` in `oxel-lab`, guard GrunclePug/oxel#100: `Diagnostics::body_solid_impulse_ns` records sprung-body debris recoil separately from total `solid_impulse_ns`, so simultaneous wheel hits in any direction leave panel knock sound and inferred stone mass unchanged while total recoil and vehicle momentum keep both contributions.

# Impact driver step-rate invariance

- `impact_driver_delivers_steady_blows_across_step_rates` in `oxel-bodies --test bolts_tools`, the 54-variation `driver_perturbation_tests::*_perturbed` suite in `oxel-bodies --lib` (both exhibits, gravities 1.62/9.81/25 m/s², 30/60/144 Hz, start angle/speed disturbances of 1e-12..1e-6), and `bolts/steps` (`steps.driver`) in `oxel-validation` guard GrunclePug/oxel#132: releasing the ball-cam rebound brake on elapsed re-cock time (`RECOCK / rate`) rather than a world-frame spin threshold, calling `Dogs::fly()` immediately when a rebounding hammer clears `gap >= 0`, limiting `Dogs::wants` by kinematic gap-closing time whenever `gap > 0`, and zeroing bending stiffness on unloaded rigid-plate settled nuts in `Assembly::settle` keep blow counts and nut removal independent of step rate and floating-point rounding.

# Orbiter landing-ground handover

- `craft::ship::tests::from_orbit_it_lands_somewhere_else_and_somebody_walks_there`, `craft::ship::tests::delayed_landing_ground_hands_over_across_rates`, and `craft::ship::tests::stalled_landing_ground_fails_within_bounded_time` in `oxel-lab` guard GrunclePug/oxel#101: `Shown::sealed` keeps the hatch sealed while the ship stands on provisional ground (`!f.stands || f.away`) so the pilot cannot step out onto the wrong chart before `Below::change` hands over; early and delayed workers both keep the flight loop non-blocking, reach `stands && !away && ground == chart` consistently at 30, 60 and 144 Hz, complete the walk and return home, and a worker that never finishes fails the handover check within bounded time with state diagnostics.

# Staged store stall guards

- In `oxel-ground --features store --lib`, `atlas::store::tests::deferred::staged_retirements_merge_without_waiting_while_disk_stalls`,
  `staged_retirements_wait_only_at_hard_pending_limit` and `stalled_pending_and_staged_tiles_all_save_on_quit`
  hold the disk for 120 ms and check the wait counter, elapsed `wait_ns` and the saved tiles on quit.
  The lab reports this time per step as `store_wait_ms` beside `systems_ms`.
  The `atlas::store::tests::stalls` tests hold back a read while independent edits reach the writer.
  A blocked transfer waits for its preview without repeating live measurements on idle steps, even after
  a read failure. A handoff with no tiles, air or clock to write must leave the writer asleep.
  Soil, water and snow crossing between live and retiring neighbours must reach the same root.
  While the writer is busy, each 32 MiB of net new staging triggers a merge. Sheets held for a
  preview count once toward that threshold and always count toward the hard limit.
  Replacing a staged or pending key charges only the new sheet. A staged replacement keeps both
  directions of a transfer until publication. The 512 MiB limit includes live captures.
  Only at that limit may a step wait for the writer or a read blocking retirement, with one warning per store.
  `store::tests::edits` checks merged and staged edits through return, quit and reopen. `store::tests::errors` checks
  that a full slot keeps later edits in memory and reports the failure once on drop.
  Run the full `oxel-systems` package alongside these checks. Its import checks include the source size
  limit, and its number checks recognize test fixtures in `tests.rs` and `tests/`.

# Saved terrain physics and read timing

- `atlas::store::tests::drives::saved_drive_matches_across_reply_timing`, `periodic_and_cloud_saves_do_not_install_before_due`,
  `a_tyre_rut_on_a_preview_survives_the_reveal`, `soil_dug_and_water_poured_on_a_preview_balance_on_reveal` and `open_and_rescue_load_exact_ground_without_dropping_vehicle`
  in `oxel-ground --features store --lib`, `ground_store::ruts_and_excavations_survive_return_and_restart`
  in `oxel-ground` and `field::store::tests::person_and_rescue_on_stored_ground_stay_level_across_reveal`
  in `oxel-lab` guard #116. Stored terrain outside the climate hold wakes on a step-8 preview.
  The priority reader reveals detail at `due = now + REVEAL_S` after 0.25 s of simulated time.
  `atlas::store::tests::drives` compares poses, wheel loads and flow for on-time replies in different
  orders. Late replies may change motion, must balance stocks and count once in `Loading::late_reads`.
  Periodic and cloud saves cannot bring the reveal forward. Open, rescue and spawn use
  `Domain::load_ground_at` for exact placement outside the step. `tests::previews` and `tests::prints` bound cancelled
  requests by the larger of 256 and twice the wanted count, invalidate stale prefetches on publication
  and clear replaced scuffs with or without a cached copy. `store::tests::errors` records failures even before
  reveal and keeps edited previews unresolved. Returning or requesting exact placement retries the
  failed read without losing the first error, even if the player asks for placement on the same tile.

# Woodland bracken

- `oxel-plants` → `bracken_uses_sourced_fronds_and_keeps_cuts_ordered` verifies
  pinna-by-pinna 3D bracken stays within 224 triangles, keeps scattered single-frond
  roots and rank-ordered LOD cuts, and bakes four distinct tapering pinna cutouts on `BRACKEN_PAGE`.

# DLSS Ray Reconstruction

These need the `dlss` feature. The first runs on any card, the others on one that supports Ray Reconstruction.

- `oxel-ground-render` → `the_guides_follow_the_material_and_not_the_weight_of_its_mirror` reads back both albedo guides
  for bare metal, metal and paint below a coat, dull stone and open ground. Metal has no diffuse part, also where its
  deferred reflection has faded out. Before the scene for rays is complete, the packed bits are only a roughness.
- `the_picture_keeps_its_place_and_its_edges` lays the last pictures of a lens that stands, turns or slides at 20 m/s
  over one of twice the size from the same place. They lie within 0.08 px of it and keep most of its contrast. With the
  sign of the jitter turned around, a still picture went to and fro by 0.25 px.
- `a_point_of_unknown_motion_stands_still_in_the_world` compares the motion that DLSS gets, for ground and sky without
  a known one, with the last lens at every pixel.
- `a_lens_under_water_leaves_the_picture_to_the_temporal_resolve` dips the lens and comes up again. The resolver
  changes in the picture that crosses the water, both ways.
- `the_guides_compile_once_and_beside_the_others` finds their pipeline among the prepared ones, and the same one after
  a change of size and quality.
- `other_threads_submit_and_map_while_contexts_go` drops nine contexts while another thread uses the queue. The copy of
  `dlss_wgpu` in `vendor` waits through wgpu for that, since `vkDeviceWaitIdle` needs all queues to itself.
- `reconstructs_the_output_after_cuts_resizes_and_switching_denoisers` looks for black rows in the first frame after
  each switch, and checks that the pipelines for it are prepared with the others.
- `oxel-lab` → `ray_reconstruction_only_appears_for_supported_rays_and_remembers_off` carries Off and Balanced through
  a start of a build whose own default is the same. `picture_upscale_obeys_game_world_and_scene` checks that a button
  changes the scene that overrides the game, and leaves the game alone.

# Cost of a simulation step

Counts, never times. Each stands for work that a fast drive did more than once.

| Crate | Test | What it holds |
| --- | --- | --- |
| oxel-ground | `a_footprint_asks_once_for_each_cell_that_a_hull_fills` | A hull fills a tile beside four others. The pressure on a vehicle looks up what bodies hold back 320 times, once for each cell and for each neighbour at the rim, not for each face. |
| oxel-bodies | `mobile_bodies_ask_once_in_a_step_for_the_box_of_a_wall` | Five fixed blocks and four crates lie near a wheel. A step works out five boxes of fixed bodies, not twenty. |
| oxel-vehicle | `a_vehicle_at_rest_in_water_meets_it_once_in_a_step` | Each build of the fleet stands in water at 30, 60 and 144 Hz. At rest it meets the water once in a step and presses the ground no more. A change of 60 N does not wake it, 120 N and a hole under a wheel do. |
| oxel-lab | `a_parked_one_rests_in_a_puddle_and_holds_its_water_back` | Each craft with wheels stands in 12 cm of real water at 30, 60 and 144 Hz. It falls asleep, stays where it is, keeps the water out of its place and wakes on a push. With the player 100 m away no solver steps it. |
| oxel-ground | `the_ground_of_a_tile_is_worked_out_once` | Three askers, one computation, the same bits as cell by cell. Walls start anew, and old tiles make room. |
| oxel-ground | `a_driver_finds_the_ground_ahead_worked_out` | A drive across 16 rows of tiles. From the ninth on, no tile that comes into reach still has to be worked out. |
| oxel-ground | `a_scout_asks_for_the_heights_ahead_itself`, `nobody_asks_for_heights_ahead_while_the_scout_has_no_room` | Hills under a reach of two metres up and down. The thread of the tick asks for no height of the ground ahead, where it asked for 361, and the scout works out the same tiles as before. With both places taken nobody asks for any. |
| oxel-ground | `worlds_that_ask_at_once_share_two_places_ahead` | Eight threads ask for a place at the same moment, two thousand times. Never more than two get one. |
| oxel-lab | `nobody_looks_for_a_craft_that_makes_no_sound` | A parked car beside the pickup of the player at 30, 60 and 144 Hz. Only the craft of the player and those that turn, roll or slip get a sight line to the ears. |
| oxel-ground | `a_look_at_an_old_track_splits_only_the_cells_around_it` | A look at one place beside tracks whose finer cells were put away splits one to four cells of 0.14 m, not the 64 of a leaf, with the same bits as the whole leaf. |
| oxel-lab | `a_survey_reads_new_patches_at_once_and_the_others_in_turn` | Ears that travel at 12 m/s at 30, 60 and 144 Hz. A patch of water or grass is read when it comes into reach and four times a second after that, under two thirds of all reads before. |
| oxel-ground | `two_readers_of_a_finished_step_run_at_the_same_time` | Each of two readers waits for the other, a hundred times. |
| oxel-lab | `the_ears_hear_the_same_beside_the_picture_of_the_ground` | A worker takes the picture of the ground while the ears listen. The pickup drives off for two seconds, and every sample is the same as when the ears listen alone. |
| oxel-ground | `a_height_alone_is_that_of_a_whole_look` | 12,000 places on large cells, tracks, old tracks, in water and on generated ground. The height and the water alone are those of a whole look to the last bit, and nothing else gets mixed. |
| oxel-plants | `they_ask_which_way_is_up_where_they_land` | Six kinds of bits fall at 30, 60 and 144 Hz. In the air they ask for the height of the ground alone, and for its slope once for each landing. |
| oxel-ground | `a_coat_out_of_reach_looks_at_no_thrown_mud` | A hundred coats along a road at 30, 60 and 144 Hz, and mud that flies at one end. Those out of its reach look at none of its grains, and the one in its way catches all. |
| oxel-plants | `a_kerf_lends_its_joint_only_to_a_height_close_to_that`, `a_row_of_trees_that_touch_is_one_group`, `a_blow_finds_rising_joints_in_the_smallest_tree` | A joint 8 µm below a kerf is not severed for a height 8 µm above it. Trees that touch in a row form one group with the last one as its key, and 20 look-ups shorten a chain of a million links to one. Blows on trees of 0.05 to 0.5 m give joints that rise from the ground to the top, and from 0.34 m on they are where they were. |
