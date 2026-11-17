# Timing targets measure with lavapipe's default thread count (one per CPU), which
# the budgets in docs/performance.md were set at; a caller's LP_NUM_THREADS cap
# (for example a CPU cap on parallel checks) would halve the measured frame rate.
TIMED = env -u LP_NUM_THREADS

.PHONY: foliage foliage-goldens foliage-report foliage-report-full foliage-tour foliage-baseline foliage-gallery foliage-budget-test grounding-profile grounding-single-budget grounding-budget grounding-full-budget grounding-island-budget grounding-cancellation-budget grounding-playback grounding-solver-diagnosis

grounding-profile:
	$(MAKE) -C ../.. build
	../../target/release/oxel-demo headless --island --script tests/scripts/island.input.ron --profile --out ../../target/grounding-profile
	cat ../../target/grounding-profile/profile.txt

grounding-single-budget:
	cargo test --release -p oxel-demo --test grounding single_walker_grounding_cost -- --ignored --nocapture

grounding-budget:
	cargo test --release -p oxel-demo --test grounding four_walkers_budgeted_grounding_cost -- --ignored --nocapture --test-threads=1

grounding-full-budget:
	cargo test --release -p oxel-demo --test grounding four_walkers_grounding_cost -- --ignored --nocapture --test-threads=1

grounding-island-budget:
	cargo test --release -p oxel-demo --test grounding_cost island_with_four_grounded_walkers_cost -- --ignored --nocapture --test-threads=1

grounding-cancellation-budget:
	cargo test --release -p oxel-demo --test grounding_cost simultaneous_cancellation_recovery_cost -- --ignored --nocapture --test-threads=1

grounding-playback:
	cargo test --release -p oxel-demo --test grounding native_slope_playback -- --ignored --nocapture
	cargo test --release -p oxel-demo --test grounding_recovery native_cancellation_playback -- --ignored --nocapture
	python tests/grounding/playback.py

grounding-solver-diagnosis:
	cargo test --release -p oxel-demo --test grounding_solver stress_solver_diagnosis -- --ignored --nocapture --test-threads=1

foliage:
	python tools/foliage.py

.PHONY: ranged-goldens
.PHONY: creature-goldens
creature-goldens:
	OXEL_BLESS=1 cargo test -p oxel-demo --test headless creature_encounter_golden_fresh_processes_and_save -- --nocapture

.PHONY: water-goldens
.PHONY: stairs-goldens
stairs-goldens:
	OXEL_BLESS=1 cargo test --release -p oxel-demo --test stairs stair_script_goldens_and_saved_preparations -- --nocapture

.PHONY: stairs-full
stairs-full:
	cargo test --release --locked -p oxel-demo --test stairs full_ -- --ignored --nocapture

.PHONY: stairs-captures
stairs-captures:
	cargo build --release -p oxel-demo --locked
	../../target/release/oxel-demo headless --stairs 21 --adapter software --script tests/scripts/stairs-21-blip.input.ron --shots 162,180,215,240 --dumps 162,180,215,240,599 --out ../../target/stairs-21-blip
	../../target/release/oxel-demo headless --stairs 21 --adapter software --script tests/scripts/stairs-21-restart.input.ron --shots 227,245,266 --dumps 227,245,266,599 --out ../../target/stairs-21-restart

water-goldens:
	OXEL_BLESS=1 cargo test -p oxel-demo --test terrain exact_water_shots_match_goldens -- --nocapture
	OXEL_BLESS=1 cargo test -p oxel-demo --test island -- --nocapture

ranged-goldens:
	OXEL_BLESS=1 cargo test -p oxel-demo --test headless ranged_shots_match_goldens_and_load -- --nocapture

foliage-goldens:
	cargo test -p oxel-demo --test foliage rebuild_foliage_goldens -- --ignored --nocapture

foliage-report:
	cat /proc/loadavg
	$(TIMED) cargo test --release -p oxel-demo --test foliage forest_rotation_and_budget -- --ignored --nocapture

foliage-report-full:
	cat /proc/loadavg
	$(TIMED) cargo test --release -p oxel-demo --test foliage forest_full_rotation_and_budget -- --ignored --nocapture

foliage-tour:
	cat /proc/loadavg
	$(TIMED) ../../target/release/oxel-demo headless --island --adapter software --script tests/scripts/island.input.ron --profile --out ../../target/foliage-tour
	$(MAKE) foliage-baseline
	$(MAKE) foliage-gallery
	python tools/check_foliage_budget.py ../../target/foliage-tour/profile.txt ../../target/foliage-bare-tour/profile.txt ../../target/foliage-gallery/profile.txt

foliage-baseline:
	cat /proc/loadavg
	$(TIMED) cargo test --release -p oxel-demo --test foliage island_without_foliage_profile -- --ignored --nocapture

foliage-gallery:
	cat /proc/loadavg
	$(TIMED) ../../target/release/oxel-demo headless --adapter software --script tests/scripts/tour.input.ron --profile --out ../../target/foliage-gallery

foliage-budget-test:
	python -m unittest discover -s tools -p test_foliage_budget.py

.PHONY: island-profile-build island-profile island-profile-components island-profile-test
# Build separately before reserving the measurement window.
island-profile-build:
	$(MAKE) -C ../.. sweep
	cargo test --release -p oxel-demo --test island_profile --no-run --locked

island-profile:
	@test "$(QUIET_WINDOW)" = reserved || { echo 'Coordinator must reserve a quiet window; pass QUIET_WINDOW=reserved'; exit 1; }
	$(TIMED) cargo test --release -p oxel-demo --test island_profile -- --ignored --exact island_profile --nocapture
	$(TIMED) cargo test --release -p oxel-demo --test island_profile -- --ignored --exact island_profile_bare --nocapture
	$(TIMED) cargo test --release -p oxel-demo --test island_profile -- --ignored --exact island_profile_gallery --nocapture
	python tools/summarize_island_profile.py ../../target/island-profile/full/frames.csv ../../target/island-profile/bare/frames.csv ../../target/island-profile/gallery/frames.csv

island-profile-components:
	@test "$(QUIET_WINDOW)" = reserved || { echo 'Coordinator must reserve a quiet window; pass QUIET_WINDOW=reserved'; exit 1; }
	$(TIMED) cargo test --release -p oxel-demo --test island_profile -- --ignored --exact island_profile_components --nocapture
	python tools/summarize_island_profile.py ../../target/island-profile/no-*/frames.csv

island-profile-test:
	python -m unittest discover -s tools -p test_island_profile.py

.PHONY: foliage-band
foliage-band:
	cargo test -p oxel-demo --test foliage impostor_band_and_sector -- --ignored --nocapture

.PHONY: foliage-density-shot
foliage-density-shot:
	cargo test -p oxel-demo --test foliage foliage_density_shot -- --ignored --nocapture

.PHONY: jump jump-goldens
jump:
	cargo test -p oxel-demo --test jump -- --nocapture

jump-goldens:
	OXEL_BLESS=1 cargo test -p oxel-demo --test jump -- --nocapture
