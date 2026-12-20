# One entry point for the checks: lint, then the test suite.
.PHONY: test release help
BUMP ?= patch

test: ## fmt --check, clippy -D warnings, cargo test, release.sh selftest (run before every PR and merge)
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo test
	scripts/release.sh --selftest

# Bump the version (BUMP=patch|minor|major), build + notarize, publish a GitHub release.
release: test ## Mac only: make test, bump the version (BUMP=patch|minor|major, default patch), build, notarize, publish
	scripts/release.sh $(BUMP)

help: ## Show this help
	@echo "Usage: make <target> [BUMP=patch|minor|major]"
	@echo
	@awk 'BEGIN {FS = ":.*## "} /^[a-z-]+:.*## / {printf "  %-8s %s\n", $$1, $$2}' $(MAKEFILE_LIST)
