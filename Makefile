SHELL := nix-shell
.SHELLFLAGS := --run

SOCKET := /tmp/cone.sock
GROUP := $(shell id -gn)

.PHONY: daemon status events build check test ci install

daemon:
	cargo run -p coned -- --socket $(SOCKET) --group $(GROUP)

status:
	cargo run -p cone -- --socket $(SOCKET) status

events:
	cargo run -p cone -- --socket $(SOCKET) events --watch

build:
	cargo build

check:
	cargo check --all-targets

test:
	cargo test

ci: build check test

install:
	./scripts/install.sh
