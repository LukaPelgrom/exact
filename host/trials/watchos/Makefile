# Run from the checkout root with make -f host/trials/watchos/Makefile.
src := host/trials/watchos
out := target/watch-trial
app := $(out)/WatchTrial.app
phone := $(out)/Phone.app
watch := $(phone)/Watch/WatchTrial.app
target := aarch64-apple-watchos-sim
entry ?= $(src)/Counter.contract
define watch_plan
target/debug/contract build "$(1)/app.contract" --entry watch -o $(2)
test "$$(plutil -extract role raw $(2).admission.json)" = watch || { echo "Declare a watch entry in app.json." >&2; exit 1; }
endef
driver := -I $(out) -import-objc-header apple/include/Session.h $(out)/Scene.swift $(src)/WatchDriver.swift
export CARGO_TARGET_DIR := target

.PHONY: test prepare simulator companion observe run

define copy_scene
import json, pathlib, shutil
with open("$(out)/build.jsonl") as build:
    scene, = (pathlib.Path(row["out_dir"]) for row in map(json.loads, build)
              if row["reason"] == "build-script-executed" and "#exact-scene@" in row["package_id"])
for file in ("Scene.h", "Scene.swift"):
    shutil.copy(scene / file, "$(out)")
endef
export copy_scene

test: prepare
	target/debug/contract build $(src)/Counter.contract -o $(out)/counter.plan
	target/debug/contract build $(src)/Styled.contract -o $(out)/styled.plan
	$(call watch_plan,$(src)/workout,$(out)/workout.plan)
	swiftc $(driver) $(src)/Conformance.swift target/debug/libexact_apple_session.a -o $(out)/check
	$(out)/check $(out)/counter.plan $(out)/styled.plan $(out)/workout.plan

prepare:
	mkdir -p $(out)
	cargo build --locked -p contract
	cargo rustc --locked -p exact-apple-session --lib --crate-type staticlib --message-format=json-render-diagnostics > $(out)/build.jsonl
	python3 -c "$$copy_scene"

# Set project to an app directory to exercise its declared watch entry.
simulator: prepare
	mkdir -p $(app)
	$(if $(project),$(call watch_plan,$(project),$(out)/watch.plan),target/debug/contract build "$(entry)" -o $(out)/watch.plan)
	cp $(out)/watch.plan $(app)/watch.plan
	settings=; keeps=$$(cargo run --locked -p exact-core-link -- --has-root-settings $(out)/watch.plan) && \
		if test "$$keeps" = 1; then settings="--cfg exact_root_settings"; fi && \
		WATCHOS_DEPLOYMENT_TARGET=26.0 cargo rustc --locked --release --lib --crate-type staticlib \
		--target $(target) -p exact-apple-session -- $$settings
	xcrun --sdk watchsimulator swiftc -Osize -Xlinker -dead_strip -target arm64-apple-watchos26.0-simulator \
		$(driver) $(src)/WatchApp.swift \
		target/$(target)/release/libexact_apple_session.a -o $(app)/WatchTrial
	cp $(src)/Info.plist $(app)
	codesign --force --sign - $(app)
	codesign --verify $(app)

# Stage a copy so ordinary iOS builds never include the trial.
define embed
import json, pathlib, plistlib, shutil
out = pathlib.Path("$(out)")
phone = pathlib.Path("$(phone)")
source = json.loads((out / "phone.json").read_text())["result"]["bundle"]
if phone.exists():
    shutil.rmtree(phone)
shutil.copytree(source, phone)
watch = pathlib.Path("$(watch)")
watch.mkdir(parents=True)
for name in ("WatchTrial", "watch.plan", "Info.plist"):
    shutil.copy(pathlib.Path("$(app)") / name, watch)
parent = plistlib.loads((phone / "Info.plist").read_bytes())
plist = watch / "Info.plist"
info = plistlib.loads(plist.read_bytes())
del info["WKWatchOnly"]
info["WKCompanionAppBundleIdentifier"] = parent["CFBundleIdentifier"]
info["CFBundleIdentifier"] = parent["CFBundleIdentifier"] + ".watchkitapp"
info["WKRunsIndependentlyOfCompanionApp"] = True
for key in ("CFBundleName", "CFBundleVersion", "CFBundleShortVersionString"):
    info[key] = parent[key]
plist.write_bytes(plistlib.dumps(info))
endef
export embed

companion: project ?= $(src)/workout
companion: simulator
	cargo run --locked -p exact-apple-tool -- build simulator --manifest-id --app "$(project)/app.contract" core > $(out)/phone.json
	python3 -c "$$embed"
	codesign --force --sign - $(watch)
	parent=$$(plutil -extract CFBundleIdentifier raw $(phone)/Info.plist) && \
		test "$$(plutil -extract WKCompanionAppBundleIdentifier raw $(watch)/Info.plist)" = "$$parent" && \
		test "$$(plutil -extract CFBundleIdentifier raw $(watch)/Info.plist)" = "$$parent.watchkitapp"
	codesign --force --sign - $(phone)
	codesign --verify --deep --strict $(phone)

observe: companion
	python3 $(src)/observe.py

run: simulator
	xcrun simctl install "$(device)" $(app)
	xcrun simctl launch --terminate-running-process "$(device)" dev.exact.trial.watchkitapp
