# Run from the repository root: make -f docs/grounding-comparison.mk <target>.
include config.mk

.PHONY: check sweep stair-tail

check:
	$(CARGO) test -p oxel-demo --test grounding_comparison

sweep:
	$(CARGO) test --release -p oxel-demo --test grounding_comparison release_length_sweep -- --ignored --nocapture --test-threads 1

stair-tail:
	$(CARGO) test --release -p oxel-demo --test grounding_comparison current_stair_search_tail -- --ignored --nocapture --test-threads 1
