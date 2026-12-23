.PHONY: all test check clean

all: bin/tmux-open-hints

ifeq ($(shell uname -s),Darwin)
ifneq ($(shell xcrun --find swiftc 2>/dev/null),)
all: bin/JumpOverlay
endif
endif

bin:
	mkdir -p $@

bin/tmux-open-hints: Cargo.toml Cargo.lock $(wildcard src/*.rs src/render/*.rs) themes.txt Makefile | bin
	cargo build --release --locked --target-dir target
	cp target/release/tmux-open-hints $@.new
	mv $@.new $@

bin/JumpOverlay: $(wildcard macos/*.swift) Makefile | bin
	swiftc -O $(filter %.swift,$^) -o $@.new
	mv $@.new $@

test: all
	cargo test --release --locked
	./tests/terminal.sh

check:
	cargo fmt --check
	cargo clippy --release --locked --all-targets -- -D warnings
	shellcheck jump.tmux tests/terminal.sh

clean:
	cargo clean --target-dir target
	rm -f bin/tmux-open-hints bin/JumpOverlay
