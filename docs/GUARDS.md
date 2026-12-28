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

- `oxel-ground` → `two_splashes_leave_the_dry_paint_between_them`, `a_real_impact_pays_for_the_wet_paint_only_once` and `loose_water_outside_the_pores_goes_back_as_drops` check the contact footprint, the transfer of liquid from a panel to visible paint and the water in a falling clump of soil or snow.
- `oxel-ground` → `water_soon_leaves_the_floor_at_a_few_low_points` weighs the discharge before and after five seconds, counts late outlets and checks the last drop at 30, 60 and 144 Hz. `a_lip_with_a_blocked_centre_uses_its_clear_end` reproduces a flooded rear sill. The other film tests check the bed, slopes, wind, drop sizes and conservation of water, mud and momentum.
- `oxel-coat` → `clean_glass_holds_less_than_paint_or_trim` weighs the water left by a slow dip of a clean vertical plate. `oxel-vehicle-render` → `the_pickup_keeps_its_glass_trim_and_metal_separate` measures the areas of the finishes on the actual body and wheel.
- `oxel-coat` → `a_shoreline_stops_at_the_last_wet_spot`, `crossing_the_waterline_again_only_tops_up_the_film` and `moving_out_of_a_pond_releases_the_drying_mask` check the waterline, the mass removed and drying after a move. `mist_reaches_only_the_exposed_side_within_the_cloud` checks the direction and footprint of incoming mist.
- `oxel-lab` → `a_drip_reports_the_water_that_left_only_once` matches the amount, interval, diameter and origin reported to sound to the lost mass, excluding evaporation. A paused update must not repeat it.
- `oxel-coat-render` → `a_frame_touches_each_changing_tile_once` and `the_card_keeps_both_endpoints_and_writes_all_gutters` count changed tiles and read the texture back on the card. Three parts blend forwards and backwards, become clean and regain a skipped state. After a muddy tile gives way to clear water the compact packet must clear all three layers of the old deposit. A second upload before drawing must preserve every pending part. Reusing endpoints sends no pixels. `snow_reprojects_to_the_last_picture_on_paint_and_glass` checks motion across the same transfer. `oxel-ground-render` → `every_loop_in_a_shader_ends` checks the bound on the walk from a texel to its copies along chart edges.
- `oxel-ground` → `meeting_streams_have_one_wet_area_and_one_lip` checks the wet area, cargo, velocity and gathered water after streams meet. `a_stream_cornered_behind_the_wheel_can_run_down_the_side` puts 393 ml behind a blocked wheel arch and balances the remaining water, evaporation and discharge eight seconds later.
- `oxel-coat` → `a_damp_door_holds_pinned_water_in_place` keeps a thin wet mark on a dirty and a clean door. `an_upright_window_sheds_its_excess_in_seconds` measures the runoff, outlet height and remainder at 30, 60 and 144 Hz. `a_crosswind_wakes_parked_drops` starts a gust after the film comes to rest.
- `oxel-coat` → `sun_and_wind_dry_a_film_where_they_reach_it`, `warmth_from_below_reaches_the_nearest_panel_first` and `the_thin_edge_of_a_wet_patch_recedes_first` compare identical patches in shade and sun, close to and away from a heater, and at the edge and centre of a patch.
- `oxel-coat` → `the_current_takes_its_share_even_when_the_tyre_rests` checks that a current and the same relative speed through still water wash away the same amount at three rates. `oxel-lab` → `sedan_gets_dirty_and_washes_like_pickup` drives from mud into a clean flooded puddle.
- `oxel-coat` → `the_load_follows_only_the_mass_that_changed` compares incremental mass and moments against a fresh coat. `oxel-coat-render` → `spot_edits_match_rebuilding_the_whole_picture` compares snapshots after single changes and missed ticks.
- `oxel-lab` → `time_the_soaked_pickup` (ignored) times the real pickup with dirt and water on every part, on a prescribed course on land and in a ford. Use the play profile and an idle machine. The output gives average step time and median and p95 on the steps that trade material.
- `oxel-lab` → `the_wheel_arch_keeps_vertical_rain_off_the_tread` lifts the pickup clear of ground and spray and compares the rain reaching its body and tyres. Only the shoulders project past the wheel arches.
- `oxel-coat` → `a_gentle_current_picks_up_sand_before_clay_or_gravel` weighs the loss of each mineral under 1.83 Pa against the loose-grain and cohesive laws at 30, 60 and 144 Hz. It balances each deposit with the bed.
- `oxel-coat-render` → `rain_darkens_trim_before_it_glitters` reads the rendered panels back on the card. It measures the area of darkening and bright glints, compares motion on a pinned film and running water, distinguishes wet and dry mud, and lets a patch evaporate to expose the dry surface again. Set `OXEL_WET_PANELS` to an existing directory to keep the pictures.
- `oxel-ground` → `a_stream_at_the_overlap_finds_the_outer_panel` follows water and mud where two hull boxes overlap at 30, 60 and 144 Hz. `the_tailgate_drains_onto_the_bumper` follows a broad stream that passes the end of a step. `what_met_the_truck_in_a_ford_is_on_it_or_has_left` (ignored, long replay) drives a pickup through half a metre of water, then parks it. It balances both masses every step, checks the water left in the world, and limits the thickest patch after 72 seconds at 15, 60 and 240 Hz.
- `oxel-coat` → `one_wet_row_survives_a_wide_sweep` compares the exact water uptake on a seven-centimetre channel across a wide body, with and without a cached grid, including one that exceeds the cache limit.
- `oxel-coat-render` → `a_streak_on_paint_moves_before_a_deep_sheet_forms` checks motion at 75 g/m² on a vertical painted panel. `a_wet_underside_keeps_its_shape_at_grazing_angles` measures how much of the lower face of a wet plastic lip becomes a bright patch.

# Rendering guards

Run these with the simulation profile of nextest.

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-plants | `grass_cuts_only_drop_blades_that_have_closed` | The four grasses have opaque strips with separate edge normals. At every change of index count, the omitted strips have already shrunk to their roots. |
| oxel-plants | `the_outer_tiles_have_the_same_stones` | Asking for stones alone yields the same packed instances as asking for the whole tile. |
| oxel-plants-render | `stones_keep_their_places_in_every_tile` | Every level of the tile cache keeps the entire stone population. |
| oxel-props-render | `a_pixel_wide_rock_is_whole_even_at_the_side_of_the_picture` | A one-pixel diameter remains outside the fade band at the centre and edge of a 5120 × 1440 view, including beyond the shadow rays. |
| oxel-ground-render | `floor_motion_follows_wind_pressure_and_new_tiles` | Wind and pressure move the previous positions of both opaque blades and cutouts. A new tile starts without history. |
| oxel-ground | `leaving_stops_even_the_first_row_of_far_land` | An abandoned read stops before another column, even mid-row, and appends no partial rectangle. |
| oxel-ground | `every_box_keeps_the_column_and_its_two_centred_slopes` | Across all ten levels the three rolling rows give the same bytes as sampling the centre and its four neighbours independently. |
| oxel-ground-render | `coarse_reads_end_just_beyond_the_mesh`, `a_box_that_moves_reads_what_is_new_and_nothing_twice` | Far reads cover the mesh with filter room at large and negative coordinates. Check every texel after jumps, resizes and moves across the end of an image. |
| oxel-ground-render | `all_the_boxes_let_go_when_the_picture_leaves` | Leaving a world cancels work in progress and waiting requests before the loaders join. In a live High view of Planet at River bay, drive, quit while the land loads and reopen the same store. Check exit within two seconds and probe the last stretch of ruts after reloading. |
| oxel-ground-render | `closing_during_the_first_scan_skips_the_rest` | When the window closes in the opening view, stop decoding scans between layers. Repeat the live Planet exit during the first picture, shader compilation and handover. |
| oxel-ground | `closing_during_the_first_look_leaves_the_next_rows_unread`, `closing_between_read_and_draw_discards_the_unfinished_grid` | Closing a live grid stops both passes before taking more rows and leaves no partly updated picture. |
| oxel-lab | `closing_either_prevents_the_first_save_or_waits_for_it`, `the_starting_wheel_loads_before_the_first_contact` | Closing during startup either prevents the slot from opening or waits for it. Also quit just after travelling and reopen each visited slot. Even with a cold shader cache the Linux process must return success within two seconds. |
| oxel-chunks (disk), oxel-lab | `closing_during_verification_stops_between_pages`, `closing_during_open_never_replaces_the_existing_slot`, `closing_after_verification_still_publishes_the_last_write`, `closing_before_the_opening_slot_skips_first_contact` | Close during a cold read of a large existing Planet slot. Stop the opening scan within two seconds. Reopen the slot and verify the previous edits. A stop flag after opening cannot cancel any write. |
| oxel-ground | `a_live_print_sends_only_its_changed_cells` | One new tyre mark changes just its cell. A veil keeps the existing allocation and changes no shape. Removing a mark still clears the old shape. |
| oxel-ground (store) | `successive_saves_compare_against_the_same_generated_ground` | Fill, drain and empty a cell. Read the published depth after each save. The writer must visit the generator only on the first edit. |
| oxel-ground (store) | `a_long_trail_reuses_the_unchanged_start_of_each_tile`, `a_generated_comparison_keeps_every_bit_of_the_ground` | Saving 1,024 terrain tiles twice needs no second visit to the generator. Check each scalar, including signed zero, and the space for 1,600 Divide tiles. |
| oxel-ground (store) | `closing_and_explicit_saves_do_not_wait_for_the_slot_timer` | A flush covers all queued changes at once. Closing the channel with a pending edit still delivers that edit. Repeat the live quit check after driving for a minute on wet ground and reopening the slot. |
| oxel-ground (store) | `a_wet_trail_releases_old_roots_before_the_next_large_allocation`, `pressure_releases_intermediate_ticks_before_the_first_64` | Bound old history by the bytes written as well as by file growth. Keep both the generated and the latest published ground. |
| oxel-ground (store) | `closing_a_busy_slot_takes_the_last_snapshot_once`, `closing_a_busy_slot_leaves_optional_collection_for_next_time` | Close while an automatic save falls behind. Write the remaining edits together. Defer history collection only if doubling the estimated use fits. |
| oxel-lab | [Final blind trace](../games/lab/REPLAY.md) | On two copies of a long Divide drive, take a grid of probes across saved tracks at the edge of the active terrain. Run `--blind --frames 1 --store DIR` three times on each. The last record must agree on soil, height, ruts, water and pitch, even with reads still pending at frame zero. |
| oxel-lab | `every_surface_has_motion_and_a_picture_test` | The solid floor writes motion, and its shadow fragment only writes depth. |

# Driving guards

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-vehicle | `the_pickup_breathes_behind_the_headlamp_and_a_splash_drains` | On level ground 0.84 m of water and a brief wave leave it running at 30, 60 and 144 Hz. |
| oxel-vehicle | `the_local_waterline_floods_the_inlet_then_the_starter_recovers` | Only water at the moving inlet fills the air box. Repeated waves interrupt the drain. |
| oxel-ground | `it_drains_after_a_rescue_even_with_the_brake_held` | With the brakes held on dry level ground the rescued pickup drains and restarts at 30, 60 and 144 Hz. |
| oxel-burn | `a_sudden_load_releases_the_converter_before_the_engine_stalls` | When spinning tyres take hold under a limited pedal, the converter releases and the box finds first. |
| oxel-vehicle | `braking_digs_with_the_square_of_skid_between_the_samples` | Through 74% skid, doubling skid on loose sand displaces four times as much soil under a road tyre. |
| oxel-validation | `tyre/braked-to-a-stop-on-dry-sand` | Match drag and sinkage from light braking through the wedge a nearly locked tyre pushes at 94% skid (Smith and Turnage, table II). |
| oxel-ground | `a_nearly_locked_wheel_digs_itself_into_sand` | At 30, 60 and 144 Hz, match absolute depth at 94% skid in the same sand and under the same load as the braking rig. |
| oxel-ground | `a_brake_digs_little_until_the_wheel_nearly_locks` | At 30, 60 and 144 Hz check actual skid within one point at 0 and 20%. Compare the highway tyre at 20, 45 and 71% skid with the measured extra sinkage at 94%. |
| oxel-vehicle | `road_automatics_shift_earlier_for_keys_but_honour_a_full_trigger` | First upshift of the pickup, sedan and six-wheeler with both inputs. |
| oxel-lab | `the_dashboard_explains_a_flooded_pickup_and_its_restart` | Submerge the inlet at the slipway, see the warning, recover, see the drain and check the engine stays off while draining. |
| oxel-vehicle | `a_short_press_takes_the_motorcycle_towards_the_requested_side` | Ask for 10 to 100% steer on asphalt and dirt from rest to 52 m/s, including coasting and accelerating through walking speed. Bound the countersteer and check lean, heading and lateral travel after half a second at 30, 60 and 144 Hz. |
| oxel-vehicle | `the_clutch_does_not_skid_the_rear_tyre_into_a_fast_turn` | On a light stick at 40 to 52 m/s, re-engage from idle. Keep rear skid below the rider’s intervention point and turn the way asked. |
| oxel-vehicle | `walking_back_uses_the_requested_side_and_so_does_the_supporting_boot` | Stop on either foot, then back the rear axle towards the requested side. |
| oxel-vehicle | `the_rider_picks_up_the_old_lean_when_changing_sides` | A quick change of side reverses both the lean and the bend on asphalt and dirt. |
| oxel-vehicle | `a_turn_in_the_air_exchanges_spin_but_does_not_change_course` | A steering request does not push the bike sideways during a jump. |
| oxel-vehicle | `rider_and_motorcycle_keep_their_combined_spin_during_a_jump` | In the air the rider can roll the motorcycle only by taking the opposite angular momentum. |
| oxel-vehicle-render | `the_rider_looks_into_the_bend_while_pressing_the_inside_bar` | Gaze and shoulders lead the turn while both hands stay on the grips. |
| oxel-lab | `keys_and_the_stick_steer_the_motorcycle_into_the_requested_bend` | In the dirt lane a keyboard turn and a gamepad turn produce the requested lean and heading. |
| oxel-vehicle | `each_tyre_option_has_its_own_cuts` | On every vehicle the five options disagree on where the high and low parts are, even after allowing a change of depth. |
| oxel-vehicle | `the_fleet_prints_its_own_rubber_with_the_mounted_direction` | Check every tyre against the pickup and verify the angular direction of each pair. |
| oxel-ground | `the_fitted_rings_line_up_with_their_prints_in_soil` | Roll the fleet and boat trailer rings into soil and correlate the stored relief with the rubber at 30, 60 and 144 Hz. |
| oxel-ground | `a_leaning_motorcycle_prints_only_the_loaded_strip` | Neither the unloaded shoulder nor the point below the hub takes the load. |
| oxel-ground | `packed_grooves_cannot_stamp_the_clean_pattern` | A clogged tyre leaves a mark without its clean relief. |
| oxel-ground | `rolling_lugs_repeat_at_the_tyre_pitch_and_full_slip_scrapes_a_groove` | Check the pitch of the rolling print and the continuous groove under full slip. |
| oxel-lab | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT` | With Pillow, look out through each of 24 sidewalls. A reversed surface blocks the lane. Also inspect each rim, inboard face and loaded tread. Repeat with `--rain` in a second directory for the wet coat. |
| oxel-vehicle-render | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT --spare` | The roof spare on the six-wheeler has its own skin. From a point in the rubber looking up the camera sees sky. |
| oxel-vehicle-render | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT --bed-spare` | Look up through the pickup's spare. The bed and cab keep their own finishes. Repeat with `--rain` to include the film on the tyre. |
| oxel-props-render | `python3 tools/vehicles/wheel_views.py BINARY OUTPUT --trailer` | Look out through both road tyres and the jockey wheel of the parked boat trailer in the last long bay at the lake. Inspect both walls, the hub, and the full trailer at two distances. |
| oxel-vehicle-render | `the_same_road_dirt_fills_more_of_the_shallower_grooves` | Spread dirt on one half of the pickup wheel. Switching between highway and mud tyres keeps the displaced volume and changes the share of packed grooves. |
| oxel-vehicle-render | `the_loaded_tread_meets_the_ground_without_moving_the_rim` | Let each vehicle settle on a level road, project the drawn wheels onto their supports and check clearance to 2 mm. |
| oxel-vehicle | `an_engine_revs_against_the_brakes` | Gas and brake are two pedals: the engine revs up and the car stays. |
| oxel-vehicle | `the_pedal_back_brakes_the_rear_axle_and_then_reverses` | On the move it holds the rear axle alone, and near a stand it is the reverse gear. |
| oxel-vehicle | `an_engine_without_a_driver_stops_and_starts_again` | Every engine of the fleet runs down once nobody runs it, and starts within three seconds. |
| oxel-lab | `the_wheel_zooms_out_of_a_craft_and_back` | One step beyond the whole field of view leaves the cab, and one nearer than the window goes in. |
| oxel-lab | `both_pedals_work_at_once` | W with S is gas against the rear brake, and W with Space gas against all of them. |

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

# Driving guards

| Crate | Test | What it checks |
| --- | --- | --- |
| oxel-vehicle | `an_engine_revs_against_the_brakes` | Gas and brake are two pedals: the engine revs up and the car stays. |
| oxel-vehicle | `the_pedal_back_brakes_the_rear_axle_and_then_reverses` | On the move it holds the rear axle alone, and near a stand it is the reverse gear. |
| oxel-vehicle | `an_engine_without_a_driver_stops_and_starts_again` | Every engine of the fleet runs down once nobody runs it, and starts within three seconds. |
| oxel-lab | `the_wheel_zooms_out_of_a_craft_and_back` | One step beyond the whole field of view leaves the cab, and one nearer than the window goes in. |
| oxel-lab | `both_pedals_work_at_once` | W with S is gas against the rear brake, and W with Space gas against all of them. |


## Animal calls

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
