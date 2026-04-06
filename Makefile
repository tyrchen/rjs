build:
	@cargo build

test:
	@cargo nextest run --all-features

run:
	@cargo run --package rjs-cli -- $(ARGS)

repl:
	@cargo run --package rjs-cli

fmt:
	@cargo +nightly fmt

lint:
	@cargo clippy -- -D warnings

test262:
	@cargo nextest run --all-features -E 'test(test262) | test(test_should_comply)'

test262-runner:
	@cargo run --package test262-runner -- $(ARGS)

check: fmt lint test
	@echo "All checks passed!"

release:
	@cargo release tag --execute
	@git cliff -o CHANGELOG.md
	@git commit -a -n -m "Update CHANGELOG.md" || true
	@git push origin master
	@cargo release push --execute

update-submodule:
	@git submodule update --init --recursive --remote

.PHONY: build test run repl fmt lint check test262 test262-runner release update-submodule
