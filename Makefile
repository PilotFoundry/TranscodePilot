CARGO ?= cargo
BUN ?= bun
APP_BUNDLE ?= apps/desktop/src-tauri/target/release/bundle/macos/TranscodePilot.app
APP_IDENTIFIER ?= io.github.PilotFoundry.TranscodePilot

.PHONY: doctor icon check build dev app verify package clean

doctor:
	./scripts/doctor

icon:
	./scripts/build-icon

check:
	$(CARGO) test --workspace
	cd apps/desktop && $(BUN) run build

build:
	$(CARGO) build --workspace
	cd apps/desktop && $(BUN) run build
	$(CARGO) build --manifest-path apps/desktop/src-tauri/Cargo.toml

dev:
	cd apps/desktop && $(BUN) run tauri dev

app: icon
	cd apps/desktop && $(BUN) run tauri build --bundles app
	codesign --force --deep --sign - --identifier $(APP_IDENTIFIER) "$(APP_BUNDLE)"

verify:
	./scripts/verify-release "$(APP_BUNDLE)"

package:
	./scripts/package-release "$(APP_BUNDLE)"

clean:
	rm -rf target apps/desktop/dist apps/desktop/src-tauri/target .build
