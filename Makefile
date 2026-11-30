CARGO ?= cargo
BUN ?= bun

.PHONY: doctor icon check build dev app clean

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
	cd apps/desktop && $(BUN) run tauri build

clean:
	rm -rf target apps/desktop/dist apps/desktop/src-tauri/target .build
