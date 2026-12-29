include config.mk

.PHONY: all sweep anims build run test golden golden-ci crawl crawl-tour terrain-walk profile flight look look-maps look-bake terrain-maps terrain-materials proto-body bodies bodies-test preview fmt fmt-check lint ci clean install uninstall

all: build

.PHONY: example-game example-inventory example-terrain example-tiles
example-game: sweep
	$(CARGO) run --locked -p oxel-core --example game

example-inventory: sweep
	$(CARGO) run --locked -p oxel-inventory --no-default-features --example inventory

example-terrain: sweep
	$(CARGO) run --locked -p oxel-landscape --example terrain

# Opens a window. Pass ARGS='headless --help' to draw without one.
example-tiles: sweep
	$(CARGO) run --profile play --locked -p oxel-2d --example tiles -- $(ARGS)

.PHONY: crate-map crate-map-check
crate-map crate-map-check:
	$(CARGO) metadata --offline --locked --no-deps --format-version 1 | \
		python3 tools/crate-map/render.py $(if $(filter crate-map-check,$@),--check)

.PHONY: terrain-street

.PHONY: creatures
creatures:
	@for script in games/*/creatures/*.py; do \
		game=$${script%/creatures/*}; name=$$(basename "$$script" .py); \
		blender -b --python-exit-code 1 --python "$$script" -- "$$game/assets/body/$$name.glb" || exit $$?; \
	done

.PHONY: creatures-golden
creatures-golden: sweep
	OXEL_BLESS=1 $(CARGO) test --locked -p oxel-render --test frames bodies::creature_at_rest

.PHONY: creatures-test
creatures-test:
	python3 tools/creatures/test_generate.py

# Reclaim workspace release builds first so small overruns keep tests warm.
# Leave custom target directories to their owners.
sweep:
	@set -e; \
	[ -z "$$CARGO_TARGET_DIR" ] || exit 0; \
	for scope in "--workspace --release" "--workspace" ""; do \
		size=$$(du -s --block-size=1G target 2>/dev/null | cut -f1); \
		[ "$${size:-0}" -gt "$(TARGET_MAX)" ] || break; \
		echo "target/ exceeds $(TARGET_MAX) GiB, running cargo clean$${scope:+ $$scope}"; \
		$(CARGO) clean --target-dir target -q $$scope; \
	done

build: sweep
	$(CARGO) build --release --locked -p oxel-tool -p oxel-demo

.PHONY: build-no-device
build-no-device: sweep
	$(CARGO) build --release --locked -p oxel-tool -p oxel-demo --no-default-features --features oxel-demo/client

run: sweep
	$(CARGO) run --locked -p $(APP) -- $(ARGS)

.PHONY: lab
lab: sweep
	$(CARGO) run --profile play --locked -p oxel-lab -- $(ARGS)

# The simulation and the lab on it need optimization and minutes, so they are
# tested by themselves with `make test-sim`.
SIM_CRATES = oxel-ground oxel-soil oxel-hydro oxel-sea oxel-whitewater oxel-drift oxel-sky \
	oxel-plants oxel-matter oxel-systems oxel-bodies oxel-vehicle oxel-boat oxel-walker oxel-cloth \
	oxel-bolts oxel-burn oxel-planet oxel-space oxel-divide oxel-ground-render oxel-validation \
	oxel-validation-scenes oxel-lab
WITHOUT_SIM = $(SIM_CRATES:%=--exclude %)

# The demo enables every engine feature in the full suite. Match that here
# and filter in nextest so both suites can reuse the same executables.
ENGINE_TESTS = --workspace --all-features --exclude oxel-demo $(WITHOUT_SIM)
CLIENT_PACKAGES = package(=oxel-app) | package(=oxel-experimental) | package(=oxel-render) | package(=oxel-tool)

.PHONY: test-sim test-sim-full test-sim-doc
SIM_TESTS = $(CARGO) nextest run --profile sim --cargo-profile play --locked --no-fail-fast $(SIM_CRATES:%=-p %)
test-sim: sweep
	$(SIM_TESTS) $(ARGS)

test-sim-doc: sweep
	$(CARGO) test --profile play --doc --locked $(patsubst %,-p %,$(filter-out oxel-lab,$(SIM_CRATES)))

# With the tests that take minutes each.
test-sim-full: sweep test-sim-doc
	$(SIM_TESTS) --ignore-default-filter $(ARGS)

# Nextest runs each test in its own process. Cargo runs the doctests for each feature set.
RUN_TESTS = $(CARGO) nextest run --no-fail-fast --retries 0
test_package = $(RUN_TESTS) $(1) --locked && $(CARGO) test $(1) --locked --doc

.PHONY: test-demo test-engine test-render test-full test-workspace ci-full
test: test-demo test-engine

test-engine: sweep
	$(RUN_TESTS) --locked $(ENGINE_TESTS) --all-targets \
		-E 'not ($(CLIENT_PACKAGES)) | kind(lib) | kind(bin) | binary(=client) | binary(=cli)'
	$(CARGO) test --locked $(ENGINE_TESTS) --doc

test-render: sweep
	$(RUN_TESTS) --locked $(ENGINE_TESTS) --test smoke

test-full: test-modules test-workspace

test-workspace: sweep
	$(RUN_TESTS) --workspace $(WITHOUT_SIM) --all-targets --locked
	$(CARGO) test --workspace $(WITHOUT_SIM) --doc --locked

# Workspace builds unify features. Exercise each reduced build in its own Cargo invocation.
OPTIONAL_CRATES = oxel-asset oxel-inventory oxel-lifeskill oxel-core oxel-world oxel-combat oxel-character oxel-physics oxel-nav oxel-npc
SINGLE_FEATURES = oxel-asset/runtime oxel-inventory/drops oxel-inventory/events oxel-inventory/visuals \
                  oxel-core/water oxel-core/weather oxel-app/audio oxel-app/audio-device oxel-app/generated-terrain \
                  oxel-npc/movement oxel-npc/hostile oxel-combat/physics oxel-character/swim \
                  oxel-nav/doors oxel-physics/doors oxel-2d/audio-device

# Exercise real saves without the client. The full suite also checks the expensive
# search for an impossible stair contact.
test-demo: sweep
	$(RUN_TESTS) -p oxel-demo --no-default-features --locked --lib \
		--test simulation -- --skip stairs::tests::rejected_current_pose_cannot_bypass_a_step_edge

.PHONY: test-modules test-minimal test-variants
test-modules: modules test-demo test-minimal test-variants

test-minimal: sweep
	@for package in $(OPTIONAL_CRATES); do \
		$(call test_package,-p $$package --no-default-features) || exit 1; \
	done

test-variants: sweep
	$(call test_package,-p oxel-npc --features movement)
	$(call test_package,-p oxel-npc --features hostile)
	$(call test_package,-p oxel-inventory -p oxel-lifeskill -p oxel-quests)
	$(RUN_TESTS) -p oxel-app --no-default-features --all-targets --locked

golden: sweep
	OXEL_BLESS=1 $(CARGO) test --locked --workspace $(WITHOUT_SIM) --all-targets

# CI's lavapipe is the reference: copy the images a failed CI run rendered over the goldens.
golden-ci:
	@test -n "$(RUN)" || { echo "usage: make golden-ci RUN=<run id>"; exit 1; }
	gh run download $(RUN) -n oxel-test-out -D target/ci-golden-$(RUN)
	cd target/ci-golden-$(RUN) && find . -name actual.png | while read -r f; do \
		d=$${f%/actual.png}; cp "$$f" "../../$${d#./}.png"; echo "updated $${d#./}.png"; \
	done

# Pixel crawl on every camera path: the naive baselines and the anchored canvas, on lavapipe.
crawl: sweep
	$(CARGO) run --locked --release -p oxel-tool -- crawl --variants raw,surface,anchored-3 --out target/crawl

# Terrain walk shots, rotation crawl and frame times into target/terrain-walk/report.txt.
terrain-walk: sweep
	$(CARGO) test --locked --release -p oxel-demo --test terrain walk_report -- --ignored --nocapture

# The same nine-shot frame timing harness, without the rotation metrics.
.PHONY: terrain-timing
terrain-timing: sweep
	$(CARGO) test --locked --release -p oxel-demo --test terrain timing_report -- --ignored --nocapture

.PHONY: terrain-attribution
terrain-attribution: sweep
	$(CARGO) test --release --locked -p oxel-demo --test terrain timing_attribution -- --ignored --nocapture --test-threads 1

# Regression guard: original standing-height, 120-frame Haven turn.
terrain-street: sweep
	$(CARGO) test --locked --release -p oxel-demo --test terrain street_full_probe -- --ignored --nocapture

# Pixel crawl along the demo's tour, anchored and naive, on lavapipe.
crawl-tour: sweep
	$(CARGO) build --locked --release -p $(APP)
	target/release/$(APP) headless --adapter software --script games/demo/tests/scripts/tour.input.ron --crawl --out target/crawl-tour/anchored
	target/release/$(APP) headless --adapter software --script games/demo/tests/scripts/tour.input.ron --crawl --stabilize off --out target/crawl-tour/naive
	$(CARGO) run --locked --release -p oxel-tool -- crawl --report target/crawl-tour/anchored target/crawl-tour/naive

# Stage timings along the demo's tour on the best adapter, presenting at 2560x1440: target/profile/profile.txt.
profile: sweep
	$(CARGO) build --locked --release -p $(APP)
	target/release/$(APP) headless --script games/demo/tests/scripts/tour.input.ron --profile --display 2560x1440 --out target/profile
	cat target/profile/profile.txt

# Terrain flight benchmark over the demo's island, both patch-building modes, on the GPU and lavapipe (docs/development.md).
flight: sweep
	$(CARGO) test --locked --release -p oxel-render --test flight -- --ignored --nocapture --test-threads 1

# The look prototype (tools/look): every view in both material sets on lavapipe, with the
# slow-turn crawl and frame times, then a second render that must match byte for byte.
look: sweep
	$(CARGO) build --locked --release -p oxel-tool
	target/release/$(TOOL) look --adapter software --crawl --times --sheets target/look/sheets --out target/look
	target/release/$(TOOL) look --adapter software --out target/look-again
	@for f in target/look/*-scanned.png target/look/*-procedural.png; do \
		cmp "$$f" "target/look-again/$$(basename "$$f")" || exit 1; \
	done; echo "look: two runs rendered identical PNGs"
	cat target/look/report.txt

# Convert the fetched scanned sources (tools/look/fetch_scanned.py into .scratch/look-src) to the
# committed maps: the prototype's and the demo's (games/demo/assets/material/SOURCES.txt).
look-maps: sweep
	$(CARGO) run --locked --release -p oxel-tool -- look-maps --src .scratch/look-src --out tools/look/materials/scanned
	$(CARGO) run --locked --release -p oxel-tool -- look-maps --src .scratch/look-src --out games/demo/assets/material

# The terrain's map sets from the sources tools/terrain/fetch_terrain.py fetched.
terrain-materials: sweep
	$(CARGO) run --locked --release -p oxel-tool -- terrain-materials --src .scratch/terrain-src --out games/demo/assets/material

# Bake the procedural material set with Blender; deterministic, so a rerun leaves the files unchanged.
look-bake:
	blender -b --factory-startup --python-exit-code 1 --python tools/look/bake_procedural.py -- tools/look/materials/procedural

# Prototype: a female MakeHuman body (Blender + MPFB2) at four detail levels, flat and smooth (make proto-body).
proto-body: sweep
	blender -b --python-exit-code 1 --python tools/bodies/prototype.py -- target/prototypes/makehuman
	$(CARGO) run --locked --release -p oxel-tool --example body_proto -- target/prototypes/makehuman target/body-preview

# The demo player's idle, walk, run and sprint cycles plus its jump and ledge-climb clips
# from oxel anims, at the demo's gait
# speeds (oxel_character::Gaits). Run make test-demo to check the clips.
anims: sweep
	$(CARGO) run --locked --release -p oxel-tool -- anims --assets games/demo/assets body/woman --speeds 1.6,3.5,6.0 --out games/demo/assets/anim
	$(CARGO) run --locked --release -p oxel-tool -- anims --assets games/demo/assets body/yard_wolf --speeds 1.0,2.5 --out games/demo/assets/anim

.PHONY: creature-strips
creature-strips: sweep
	@for clip in idle walk run lunge; do \
		$(CARGO) run --locked --release -p oxel-tool -- preview --assets games/demo/assets anim/yard_wolf_$$clip --out target/creature-$$clip.png || exit $$?; \
	done

# Tests that two bodies dressed into one directory keep separate source records (Blender).
bodies-test:
	blender -b --python-exit-code 1 --python tools/bodies/test_sources.py

# Skinned bodies: run every games/*/bodies/<name>.py with Blender + MPFB2, writing
# games/*/assets/body/<name>.glb, dressed from MakeHuman's CC0 system assets, which
# tools/bodies/fetch_makehuman.py fetches into .scratch/makehuman-src first. Only on a machine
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
	$(CARGO) run --locked --release -p oxel-tool -- preview --assets games/demo/assets $(ASSET) --out target/preview/$(subst /,-,$(ASSET)).png

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all --check

# Inspect each consumer separately so workspace feature unification cannot hide a dependency.
.PHONY: modules
modules:
	@set -e; \
	check_deps() { \
		tree=$$($(CARGO) tree -p "$$1" --no-default-features --locked --prefix none --edges "$${3:-normal,build}" --features "$${4:-}"); \
		if printf '%s\n' "$$tree" | grep -E "^($$2) "; then \
			echo "unexpected dependency of $$1 with features [$${4:-}]" >&2; exit 1; \
		fi; \
	}; \
	gameplay='oxel-(inventory|lifeskill|quests|combat|character|npc|world)'; \
	client='oxel-(app|render|ui|audio)|wgpu|winit'; \
	physics='oxel-physics|rapier3d-f64'; \
	check_deps oxel-asset 'png|gltf'; \
	check_deps oxel-asset 'png|gltf' normal,build runtime; \
	check_deps oxel-anim 'png|gltf'; \
	check_deps oxel-core "$$gameplay|$$client|$$physics|oxel-(nav|landscape|weather|water)|gltf|png"; \
	check_deps oxel-nav "gltf|png|$$client|$$physics|$$gameplay"; \
	check_deps oxel-physics "gltf|png|$$gameplay|$$client|oxel-(nav|water|landscape)"; \
	check_deps oxel-combat "$$client|$$physics|oxel-(npc|character|nav|world)"; \
	check_deps oxel-npc "$$client|$$physics|oxel-(character|nav|combat|world)"; \
	check_deps oxel-npc "$$client|$$physics|oxel-(character|nav|world)" normal,build hostile; \
	check_deps oxel-npc "$$client|oxel-combat" normal,build movement; \
	check_deps oxel-character "gltf|png|$$client|oxel-(combat|npc|nav|world|water|landscape)"; \
	check_deps oxel-world "$$client|$$physics|oxel-(character|npc|combat|nav|landscape)"; \
	check_deps oxel-weather 'oxel-(core|landscape|water)|gltf|png'; \
	check_deps oxel-water 'oxel-(core|landscape|physics|weather)|wgpu|winit'; \
	check_deps oxel-ui "gltf|png|$$gameplay|$$physics|oxel-(app|render)|wgpu|winit"; \
	check_deps oxel-render "$$gameplay"; \
	check_deps oxel-landscape "$$gameplay"; \
	check_deps oxel-app 'cpal|alsa|alsa-sys' normal,build audio,generated-terrain; \
	check_deps oxel-app "cpal|alsa|alsa-sys|gltf|$$gameplay|oxel-(landscape|audio)|$$physics"; \
	check_deps oxel-inventory 'oxel-(core|asset|lifeskill|quests|combat|character|world|npc)|gltf|png'; \
	check_deps oxel-inventory 'oxel-(lifeskill|quests|combat|character|world|npc)|gltf|png' normal,build events,visuals; \
	check_deps oxel-inventory 'oxel-(core|lifeskill|quests|combat|character|world|npc)|gltf|png' normal,build drops; \
	check_deps oxel-tiles "$$gameplay|$$client|$$physics|oxel-(core|asset|nav|landscape|water|weather)|gltf|png"; \
	check_deps oxel-2d "$$gameplay|$$physics|oxel-(landscape|nav)|cpal|alsa|alsa-sys"; \
	check_deps oxel-quests 'oxel-(inventory|lifeskill|core|asset)'; \
	check_deps oxel-lifeskill 'oxel-(quests|landscape|water)|gltf|png'; \
	check_deps oxel-lifeskill 'oxel-(quests|landscape)|gltf|png' normal,build fishing; \
	check_deps oxel-demo 'cpal|alsa|alsa-sys' normal,build client; \
	check_deps oxel-demo 'oxel-(app|render)|wgpu|winit|cpal|alsa|alsa-sys' normal,build,dev

# Clippy checks many isolated feature sets that rarely get rebuilt together.
# Cargo excludes test = false targets even with --all-targets, so name them too.
lint: export CARGO_INCREMENTAL = 0
lint: export CARGO_PROFILE_DEV_DEBUG = false
lint: sweep modules
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings
	$(CARGO) clippy --workspace --locked --test flight --test foliage --test island_profile -- -D warnings
	@set -e; for package in $(OPTIONAL_CRATES); do \
		$(CARGO) clippy -p $$package --no-default-features --all-targets --locked -- -D warnings; \
	done
	@set -e; for feature in $(SINGLE_FEATURES); do \
		$(CARGO) clippy -p "$${feature%/*}" --no-default-features --features "$${feature#*/}" --all-targets --locked -- -D warnings; \
	done
	$(CARGO) clippy -p oxel-app --no-default-features --all-targets --locked -- -D warnings
	$(CARGO) clippy -p oxel-demo --no-default-features --all-targets --locked -- -D warnings

.PHONY: vuln
vuln:
	$(CARGO) audit

# Build each feature set separately. Cargo locks the shared build directory,
# but nextest can run completed suites while Cargo works on the next one.
# Honor an explicit make -j limit, including -j1.
CI_FLAGS = $(if $(filter -j%,$(MAKEFLAGS)),,--jobs) --output-sync=line --no-print-directory
ci: vuln
	$(MAKE) $(CI_FLAGS) test-engine test-render test-modules lint fmt-check

ci-full: vuln
	$(MAKE) $(CI_FLAGS) test-workspace test-modules lint fmt-check

clean:
	$(CARGO) clean

install: build
	install -d $(DESTDIR)$(PREFIX)/bin
	install -m 755 target/release/$(APP) $(DESTDIR)$(PREFIX)/bin/$(APP)
	install -m 755 target/release/$(TOOL) $(DESTDIR)$(PREFIX)/bin/$(TOOL)

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/$(APP) $(DESTDIR)$(PREFIX)/bin/$(TOOL)

# Regenerate the terrain maps in target/terrain-maps/ from the default recipe.
terrain-maps: sweep
	$(CARGO) run --locked --release -p oxel-landscape --example maps
