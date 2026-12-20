# One entry point for the checks: lint, then the test suite.
.PHONY: test
test:
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo test
