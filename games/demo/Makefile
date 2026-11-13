.PHONY: foliage foliage-goldens foliage-report foliage-report-full foliage-tour foliage-baseline foliage-gallery foliage-budget-test
foliage:
	python tools/foliage.py

.PHONY: ranged-goldens
.PHONY: water-goldens
water-goldens:
	OXEL_BLESS=1 cargo test -p oxel-demo --test terrain exact_water_shots_match_goldens -- --nocapture
	OXEL_BLESS=1 cargo test -p oxel-demo --test island -- --nocapture

ranged-goldens:
	OXEL_BLESS=1 cargo test -p oxel-demo --test headless ranged_shots_match_goldens_and_load -- --nocapture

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
