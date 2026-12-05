# Run `nix develop` (or use direnv) first so every tool is on PATH.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# Install the dependencies the lockfile pins.
install:
    bun install --frozen-lockfile

# Format every source.
fmt:
    cargo fmt --all
    bunx biome format --write .
    nixfmt flake.nix

# Check formatting without changing files.
fmt-check:
    cargo fmt --all --check
    bunx biome format .
    nixfmt --check flake.nix

# Lint with every warning as an error.
lint:
    cargo clippy --workspace --all-targets -- -D warnings
    bunx biome lint --error-on-warnings .

# Type-check the TypeScript packages and the configs.
typecheck:
    bunx tsc --noEmit -p .

# Run the tests.
test:
    cargo test --workspace
    bunx vitest run

# Stamp a copy of the manifests the way a release does, so a placeholder the
# release workflow would no longer find fails here, on every OS.
stamp-check:
    tmp=$(mktemp -d) && cp Cargo.toml Cargo.lock "$tmp" && perl scripts/stamp-version.pl 0.0.0-ci "$tmp"

# Everything CI runs.
ci: fmt-check lint typecheck test stamp-check
