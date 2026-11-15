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
	python tools/grounding_playback.py

grounding-solver-diagnosis:
	cargo test --release -p oxel-demo --test grounding_solver stress_solver_diagnosis -- --ignored --nocapture --test-threads=1

foliage:
	python tools/foliage.py

foliage-goldens:
	cargo test -p oxel-demo --test foliage rebuild_foliage_goldens -- --ignored --nocapture

foliage-report:
	cargo test --release -p oxel-demo --test foliage forest_rotation_and_budget -- --ignored --nocapture

foliage-report-full:
	cargo test --release -p oxel-demo --test foliage forest_full_rotation_and_budget -- --ignored --nocapture

foliage-tour:
	../../target/release/oxel-demo headless --island --adapter software --script tests/scripts/island.input.ron --profile --out ../../target/foliage-tour
	$(MAKE) foliage-baseline
	$(MAKE) foliage-gallery
	python tools/check_foliage_budget.py ../../target/foliage-tour/profile.txt ../../target/foliage-bare-tour/profile.txt ../../target/foliage-gallery/profile.txt

foliage-baseline:
	cargo test --release -p oxel-demo --test foliage island_without_foliage_profile -- --ignored --nocapture

foliage-gallery:
	../../target/release/oxel-demo headless --adapter software --script tests/scripts/tour.input.ron --profile --out ../../target/foliage-gallery

foliage-budget-test:
	python -m unittest discover -s tools -p test_foliage_budget.py
