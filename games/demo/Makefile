# Timing targets measure with lavapipe's default thread count (one per CPU), which
# the budgets in docs/performance.md were set at; a caller's LP_NUM_THREADS cap
# (for example a CPU cap on parallel checks) would halve the measured frame rate.
TIMED = env -u LP_NUM_THREADS
PROFILE_POLICY ?= quiet
PROFILE_RUN ?= run
PAIR_DRIVER = python tools/paired_island_profile.py
PAIR_ARGS = --reservation "$(QUIET_WINDOW)" --policy "$(PROFILE_POLICY)"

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

.PHONY: water-goldens water-captures water-profile water-seam-captures
.PHONY: water-inland-captures water-inland-profile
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
	OXEL_BLESS=1 cargo test -p oxel-render --test water water_goldens_and_observable_effects -- --nocapture
	OXEL_BLESS=1 cargo test -p oxel-demo --test terrain -- --nocapture match_goldens river_seam_has_one_surface_at_the_inside_bend
	OXEL_BLESS=1 cargo test -p oxel-demo --test island -- --nocapture

WATER_OUT = ../../target/water
WATER_FRAMES = bend-bank bend-above lake-shore ocean-horizon lake-under lake-bed lake-grazing lake-waterline bend-downstream bend-bank-figure bend-channel bend-raised-bank ocean-beach lake-grazing-above bend-downstream-calm bend-shallows lake-grazing-calm bend-channel-calm lake-bank-figure lake-chop
WATER_FRAMES += lake-under-oblique lake-under-lamp lake-crossing ocean-crossing
WATER_FRAMES += bend-low-bank bend-low-bank-calm bend-shallows-grazing
WATER_FRAMES += lake-chop-waterline lake-swimmer-head
WATER_FRAMES += lake-phase-sweep lake-head-1m lake-head-3m lake-head-6m
WATER_FRAMES += river-snell-bank
WATER_RES = 384x216 768x432
WATER_RUNNER ?=
WATER_SEAM_ADAPTERS ?= software RTX
WATER_SEAM_MODES = off no-bed-colour no-transmission no-depth-absorption no-reflected-sky no-foam no-lattice-snap no-course-frame no-refraction-offset no-shadows no-caustics no-shore-height no-reflection-trace domain
WATER_INLAND_OUT ?= $(WATER_OUT)/below-sea
WATER_INLAND_DEMO ?= ../../target/release/oxel-demo
WATER_INLAND_ADAPTERS ?= software RTX
WATER_INLAND_FRAMES ?= below-sea-bend below-sea-basin below-sea-under river-bed-shadow river-sun-casters

water-inland-captures water-inland-profile:
	$(MAKE) -C ../.. build
	@set -e; for res in $(WATER_RES); do \
		for frame in $(WATER_INLAND_FRAMES); do \
			if test "$@" = water-inland-profile; then \
				$(WATER_RUNNER) $(WATER_INLAND_DEMO) headless --water-frame "$$frame" --adapter RTX \
					--res "$$res" --display 2560x1440 --ticks 180 --profile \
					--script tests/scripts/water-frames.input.ron \
					--out "$(WATER_INLAND_OUT)/profile/$$res/$$frame"; \
				continue; \
			fi; \
			modes="$(WATER_SEAM_MODES)"; shots=0; ticks=0; \
			if test "$$frame" = below-sea-under; then \
				modes="off domain"; shots=0,30,60,90,120,150,180,210,240; ticks=240; \
			elif test "$$frame" = river-bed-shadow; then \
				modes="off no-shadows no-bed-colour no-transmission no-depth-absorption no-reflected-sky shadow-cascades"; \
			elif test "$$frame" = river-foliage-shadow || test "$$frame" = river-wide-foliage-shadow; then \
				modes="off sun-casters sun-coverage foliage-columns no-sun-casters-foliage"; \
			elif test "$$frame" = river-sun-casters; then \
				modes="off sun-casters sun-coverage no-sun-casters-terrain no-sun-casters-water no-sun-casters-models no-sun-casters-foliage"; \
			elif test "$$frame" = river-snell-bank; then \
				modes="off no-depth-absorption no-reflection-trace no-shore-height domain no-transmission no-sun-casters-foliage no-sun-casters-terrain"; \
				shots=10; ticks=10; \
			fi; \
			for adapter in $(WATER_INLAND_ADAPTERS); do \
				for mode in $$modes; do \
					$(WATER_RUNNER) $(WATER_INLAND_DEMO) headless --water-frame "$$frame" \
						--adapter "$$adapter" --res "$$res" --display 2560x1440 --water-debug "$$mode" \
						--script tests/scripts/water-frames.input.ron --ticks "$$ticks" --shots "$$shots" \
						--dumps "$$shots" --out "$(WATER_INLAND_OUT)/$$adapter/$$res/$$frame/$$mode"; \
				done; \
			done; \
		done; \
	done

water-seam-captures:
	$(MAKE) -C ../.. build
	@set -e; for adapter in $(WATER_SEAM_ADAPTERS); do \
		for res in $(WATER_RES); do \
			for mode in $(WATER_SEAM_MODES); do \
				shots=0; ticks=0; \
				case "$$mode" in off|domain) shots=0,30,60; ticks=60;; esac; \
				$(WATER_RUNNER) ../../target/release/oxel-demo headless --water-frame river-seam \
					--adapter "$$adapter" --res "$$res" --display 2560x1440 --water-debug "$$mode" \
					--script tests/scripts/water-frames.input.ron --ticks "$$ticks" --shots "$$shots" --dumps "$$shots" \
					--out "$(WATER_OUT)/river-seam/$$adapter/$$res/$$mode"; \
			done; \
			for yaw in left right; do \
				for mode in off domain; do \
					$(WATER_RUNNER) ../../target/release/oxel-demo headless --water-frame "river-seam-yaw-$$yaw" \
						--adapter "$$adapter" --res "$$res" --display 2560x1440 --water-debug "$$mode" \
						--script tests/scripts/water-frames.input.ron --ticks 0 --shots 0 --dumps 0 \
						--out "$(WATER_OUT)/river-seam/$$adapter/$$res/yaw-$$yaw/$$mode"; \
				done; \
			done; \
		done; \
	done

water-captures water-profile:
	$(MAKE) -C ../.. build
	@set -e; for res in $(WATER_RES); do \
		for frame in $(WATER_FRAMES); do \
			shots=0; \
			ticks=61; \
			case "$$frame" in bend-bank|lake-shore|ocean-horizon|bend-downstream|bend-bank-figure|bend-channel|bend-raised-bank|ocean-beach|lake-grazing-above|lake-grazing-calm|bend-channel-calm|lake-bank-figure|lake-chop|bend-low-bank|bend-low-bank-calm) shots=0,30,60;; esac; \
			case "$$frame" in lake-crossing|ocean-crossing|lake-chop-waterline) shots=0,15,30,45,60;; esac; \
			case "$$frame" in lake-phase-sweep) shots=0,30,60,80,105; ticks=105;; esac; \
			case "$$frame" in river-snell-bank) shots=10; ticks=10;; esac; \
			case "$$frame" in bend-shallows|bend-shallows-grazing) shots=0,30,45,60;; esac; \
			XDG_CACHE_HOME="$(abspath $(WATER_OUT)/cache)" $(WATER_RUNNER) ../../target/release/oxel-demo headless --water-frame "$$frame" --adapter auto --res "$$res" \
				--display 2560x1440 --script tests/scripts/water-frames.input.ron --shots "$$shots" \
				$(if $(filter water-profile,$@),--profile --ticks 180,--ticks "$$ticks" --dumps "$$shots") --out "$(WATER_OUT)/$@/$$res/$$frame"; \
			grep -q 'RTX 4080' "$(WATER_OUT)/$@/$$res/$$frame/run.txt" || \
				{ cat "$(WATER_OUT)/$@/$$res/$$frame/run.txt"; echo "RTX 4080 was not selected"; exit 1; }; \
		done; \
		$(if $(filter water-profile,$@),XDG_CACHE_HOME="$(abspath $(WATER_OUT)/cache)" $(WATER_RUNNER) ../../target/release/oxel-demo headless --island --adapter auto --res "$$res" \
			--display 2560x1440 --script tests/scripts/island.input.ron --profile --out "$(WATER_OUT)/$@/$$res/island"; \
			grep -q 'RTX 4080' "$(WATER_OUT)/$@/$$res/island/run.txt";) \
	done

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
	$(PAIR_DRIVER) acceptance $(PAIR_ARGS) --out ../../target/island-profile/$(PROFILE_RUN)-acceptance

foliage-baseline:
	$(MAKE) foliage-tour

foliage-gallery:
	$(MAKE) foliage-tour

foliage-budget-test:
	python -m unittest discover -s tools -p test_foliage_budget.py

.PHONY: foliage-budget-evidence
# Check the durable dated record; never build or render here.
foliage-budget-evidence:
	python tools/check_foliage_evidence.py ../../docs/performance.md

.PHONY: island-profile-build island-profile island-profile-components island-profile-water island-profile-compare island-profile-test
# Build separately before reserving the measurement window.
island-profile-build:
	$(MAKE) -C ../.. sweep
	cargo test --release -p oxel-demo --test island_profile --no-run --locked --message-format=json > ../../target/island-profile-build.json
	cargo test --release -p oxel-demo --test foliage --no-run --locked --message-format=json > ../../target/foliage-profile-build.json
	cargo test --release -p oxel-demo --test terrain --no-run --locked --message-format=json > ../../target/terrain-profile-build.json

island-profile:
	$(PAIR_DRIVER) routes $(PAIR_ARGS) --out ../../target/island-profile/$(PROFILE_RUN)-routes

island-profile-components:
	$(PAIR_DRIVER) components $(PAIR_ARGS) --out ../../target/island-profile/$(PROFILE_RUN)-components

island-profile-water:
	$(PAIR_DRIVER) water $(PAIR_ARGS) --out ../../target/island-profile/$(PROFILE_RUN)-water

.PHONY: island-profile-bodies
island-profile-bodies:
	$(PAIR_DRIVER) bodies $(PAIR_ARGS) $(PROFILE_PARTS_ARGS) --out ../../target/island-profile/$(PROFILE_RUN)-bodies

island-profile-compare:
	$(PAIR_DRIVER) optimization $(PAIR_ARGS) $(PROFILE_COMPARE_ARGS) --baseline "$(PROFILE_BASELINE)" --out ../../target/island-profile/$(PROFILE_RUN)-comparison

.PHONY: island-rotation-checks
island-rotation-checks:
	python tools/guarded_rotation.py $(PAIR_ARGS) --out ../../target/island-profile/$(PROFILE_RUN)-rotation

island-profile-test:
	python -m unittest discover -s tools -p test_island_profile.py
	python -m unittest discover -s tools -p test_quiet_profile.py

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
