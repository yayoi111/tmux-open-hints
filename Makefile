.PHONY: all test check dist release publish clean

all: bin/tmux-open-hints

ifeq ($(shell uname -s),Darwin)
ifneq ($(shell xcrun --find swiftc 2>/dev/null),)
all: bin/JumpOverlay
endif
endif

bin:
	mkdir -p $@

bin/tmux-open-hints: Cargo.toml Cargo.lock $(wildcard src/*.rs src/*/*.rs) themes.txt Makefile | bin
	cargo build --release --locked --target-dir target
	cp target/release/tmux-open-hints $@.new
	mv $@.new $@

bin/JumpOverlay: $(wildcard macos/*.swift) Makefile | bin
	swiftc -O $(filter %.swift,$^) -o $@.new
	mv $@.new $@

test: all
	cargo test --release --locked
	./tests/install.sh
	./tests/terminal.sh

check:
	cargo fmt --check
	cargo clippy --release --locked --all-targets -- -D warnings
	shellcheck jump.tmux scripts/*.sh tests/*.sh

# Package locally without publishing. Only maintainers need the cross targets.
dist:
	./scripts/dist.sh

# Prepare a PR first. Publishing requires the merged, owner-reviewed tree.
release publish:
	@./scripts/release.sh $@

clean:
	cargo clean --target-dir target
	rm -f bin/tmux-open-hints bin/JumpOverlay
