include config.mk

.PHONY: all sweep anims build run test golden golden-ci crawl crawl-tour terrain-walk profile flight look look-maps look-bake terrain-maps terrain-materials proto-body bodies bodies-test preview fmt fmt-check lint ci clean install uninstall

all: build

.PHONY: terrain-street

.PHONY: creatures
creatures:
	@for script in games/*/creatures/*.py; do \
		game=$${script%/creatures/*}; name=$$(basename "$$script" .py); \
		blender -b --python-exit-code 1 --python "$$script" -- "$$game/assets/body/$$name.glb" || exit $$?; \
	done

.PHONY: creatures-golden
creatures-golden: sweep
	OXEL_BLESS=1 $(CARGO) test -p oxel-render --test bodies creature_at_rest

.PHONY: creatures-test
creatures-test:
	python3 tools/creatures/test_generate.py

# cargo never deletes a stale build: each version bump, dependency update or feature mix leaves a
# whole copy behind. Over TARGET_MAX GiB, drop the workspace's own builds (dependencies stay
# built); if that is not enough, everything.
sweep:
	@size=$$(du -s --block-size=1G target 2>/dev/null | cut -f1); \
	if [ "$${size:-0}" -gt $(TARGET_MAX) ]; then \
		echo "target/ is $$size GiB, over $(TARGET_MAX): cleaning the workspace's builds"; \
		$(CARGO) clean --workspace -q; \
		size=$$(du -s --block-size=1G target 2>/dev/null | cut -f1); \
		if [ "$${size:-0}" -gt $(TARGET_MAX) ]; then \
			echo "target/ is still $$size GiB: cleaning everything"; \
			$(CARGO) clean -q; \
		fi; \
	fi

build: sweep
	$(CARGO) build --release --locked

run: sweep
	$(CARGO) run -p $(APP) -- $(ARGS)

test: sweep
	$(CARGO) test --workspace --all-targets
	$(CARGO) test --workspace --doc

golden: sweep
	OXEL_BLESS=1 $(CARGO) test --workspace --all-targets

# CI's lavapipe is the reference: copy the images a failed CI run rendered over the goldens.
golden-ci:
	@test -n "$(RUN)" || { echo "usage: make golden-ci RUN=<run id>"; exit 1; }
	gh run download $(RUN) -n oxel-test-out -D target/ci-golden-$(RUN)
	cd target/ci-golden-$(RUN) && find . -name actual.png | while read -r f; do \
		d=$${f%/actual.png}; cp "$$f" "../../$${d#./}.png"; echo "updated $${d#./}.png"; \
	done

# Pixel crawl on every camera path: the naive baselines and the anchored canvas, on lavapipe.
crawl: sweep
	$(CARGO) run --release -p oxel-tool -- crawl --variants raw,surface,anchored-3 --out target/crawl

# Terrain walk shots, rotation crawl and frame times into target/terrain-walk/report.txt.
terrain-walk: sweep
	$(CARGO) test --release -p oxel-demo --test terrain walk_report -- --ignored --nocapture

# The same nine-shot frame timing harness, without the rotation metrics.
.PHONY: terrain-timing
terrain-timing: sweep
	$(CARGO) test --release -p oxel-demo --test terrain timing_report -- --ignored --nocapture

.PHONY: terrain-attribution
terrain-attribution: sweep
	$(CARGO) test --release --locked -p oxel-demo --test terrain timing_attribution -- --ignored --nocapture --test-threads 1

# SPEC 8.6 regression guard: original standing-height, 120-frame Haven turn.
terrain-street: sweep
	$(CARGO) test --release -p oxel-demo --test terrain street_full_probe -- --ignored --nocapture

# Pixel crawl along the demo's tour, anchored and naive, on lavapipe.
crawl-tour: sweep
	$(CARGO) build --release -p $(APP)
	target/release/$(APP) headless --adapter software --script games/demo/tests/scripts/tour.input.ron --crawl --out target/crawl-tour/anchored
	target/release/$(APP) headless --adapter software --script games/demo/tests/scripts/tour.input.ron --crawl --stabilize off --out target/crawl-tour/naive
	$(CARGO) run --release -p oxel-tool -- crawl --report target/crawl-tour/anchored target/crawl-tour/naive

# Stage timings along the demo's tour on the best adapter, presenting at 2560x1440: target/profile/profile.txt.
profile: sweep
	$(CARGO) build --release -p $(APP)
	target/release/$(APP) headless --script games/demo/tests/scripts/tour.input.ron --profile --display 2560x1440 --out target/profile
	cat target/profile/profile.txt

# Terrain flight benchmark over the demo's island, both patch-building modes, on the GPU and lavapipe (docs/performance.md).
flight: sweep
	$(CARGO) test --release -p oxel-render --test flight -- --ignored --nocapture --test-threads 1

# The look prototype (prototypes/look): every view in both material sets on lavapipe, with the
# slow-turn crawl and frame times, then a second render that must match byte for byte.
look: sweep
	$(CARGO) build --release -p oxel-tool
	target/release/$(TOOL) look --adapter software --crawl --times --sheets docs/look --out target/look
	target/release/$(TOOL) look --adapter software --out target/look-again
	@for f in target/look/*-scanned.png target/look/*-procedural.png; do \
		cmp "$$f" "target/look-again/$$(basename "$$f")" || exit 1; \
	done; echo "look: two runs rendered identical PNGs"
	cat target/look/report.txt

# Convert the fetched scanned sources (tools/look/fetch_scanned.py into target/look-src) to the
# committed maps: the prototype's and the demo's (games/demo/assets/material/SOURCES.txt).
look-maps: sweep
	$(CARGO) run --release -p oxel-tool -- look-maps --src target/look-src --out prototypes/look/materials/scanned
	$(CARGO) run --release -p oxel-tool -- look-maps --src target/look-src --out games/demo/assets/material

# The terrain's map sets from the sources tools/terrain/fetch_terrain.py fetched.
terrain-materials: sweep
	$(CARGO) run --release -p oxel-tool -- terrain-materials --src target/terrain-src --out games/demo/assets/material

# Bake the procedural material set with Blender; deterministic, so a rerun leaves the files unchanged.
look-bake:
	blender -b --factory-startup --python-exit-code 1 --python prototypes/look/bake_procedural.py -- prototypes/look/materials/procedural

# Prototype: a female MakeHuman body (Blender + MPFB2) at four detail levels, flat and smooth (docs/prototypes/makehuman.md).
proto-body: sweep
	blender -b --python-exit-code 1 --python prototypes/makehuman/make_body.py -- target/prototypes/makehuman
	$(CARGO) run --release -p oxel-tool --example body_proto -- target/prototypes/makehuman docs/prototypes/makehuman

# The demo player's idle, walk, run and sprint cycles plus its jump and ledge-climb clips
# from oxel anims, at the demo's gait
# speeds (oxel_physics::Gaits); then cargo test -p oxel-demo --test anims.
anims: sweep
	$(CARGO) run --release -p oxel-tool -- anims --assets games/demo/assets body/woman --speeds 1.6,3.5,6.0 --out games/demo/assets/anim
	$(CARGO) run --release -p oxel-tool -- anims --assets games/demo/assets body/yard_wolf --speeds 1.0,2.5 --out games/demo/assets/anim

.PHONY: creature-strips
creature-strips: sweep
	@for clip in idle walk run lunge; do \
		$(CARGO) run --release -p oxel-tool -- preview --assets games/demo/assets anim/yard_wolf_$$clip --out docs/creature-$$clip.png || exit $$?; \
	done

# Tests that two bodies dressed into one directory keep separate source records (Blender).
bodies-test:
	blender -b --python-exit-code 1 --python tools/bodies/test_sources.py

# Skinned bodies (SPEC 9.6): run every games/*/bodies/<name>.py with Blender + MPFB2, writing
# games/*/assets/body/<name>.glb, dressed from MakeHuman's CC0 system assets, which
# tools/bodies/fetch_makehuman.py fetches into target/makehuman-src first. Only on a machine
# with both; the outputs are committed.
bodies:
	python3 tools/bodies/fetch_makehuman.py .
	@for script in games/*/bodies/*.py; do \
		game=$${script%/bodies/*}; name=$$(basename "$$script" .py); \
		echo "$$script -> $$game/assets/body/$$name.glb"; \
		OXEL="$(CURDIR)" blender -b --python-exit-code 1 --python "$$script" -- "$$game/assets/body/$$name.glb" || exit 1; \
	done

# Render one of the demo's assets to a contact sheet: make preview ASSET=model/lamp_post
preview: sweep
	@test -n "$(ASSET)" || { echo "usage: make preview ASSET=<kind>/<name>"; exit 1; }
	$(CARGO) run --release -p oxel-tool -- preview --assets games/demo/assets $(ASSET) --out target/preview/$(subst /,-,$(ASSET)).png

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all --check

lint: sweep
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

ci: fmt-check lint test

clean:
	$(CARGO) clean

install: build
	install -d $(DESTDIR)$(PREFIX)/bin
	install -m 755 target/release/$(APP) $(DESTDIR)$(PREFIX)/bin/$(APP)
	install -m 755 target/release/$(TOOL) $(DESTDIR)$(PREFIX)/bin/$(TOOL)

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/$(APP) $(DESTDIR)$(PREFIX)/bin/$(TOOL)

# Regenerate the terrain maps in docs/terrain/ from the default recipe.
terrain-maps: sweep
	$(CARGO) run --release -p oxel-terrain --example maps
