# One entry point for the checks: lint, then the test suite.
.PHONY: test release
BUMP ?= patch

test:
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo test
	scripts/release.sh --selftest

# Bump the version (BUMP=patch|minor|major), build + notarize, publish a GitHub release.
release: test
	scripts/release.sh $(BUMP)
