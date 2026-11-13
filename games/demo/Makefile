# Timing targets measure with lavapipe's default thread count (one per CPU), which
# the budgets in docs/performance.md were set at; a caller's LP_NUM_THREADS cap
# (for example a CPU cap on parallel checks) would halve the measured frame rate.
TIMED = env -u LP_NUM_THREADS

.PHONY: foliage foliage-goldens foliage-report foliage-report-full foliage-tour foliage-baseline foliage-gallery foliage-budget-test
foliage:
	python tools/foliage.py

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

.PHONY: foliage-band
foliage-band:
	cargo test -p oxel-demo --test foliage impostor_band_and_sector -- --ignored --nocapture

.PHONY: foliage-density-shot
foliage-density-shot:
	cargo test -p oxel-demo --test foliage foliage_density_shot -- --ignored --nocapture
