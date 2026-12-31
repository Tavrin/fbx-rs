#!/usr/bin/env bash
# Exercise the normalized manifest, code, tests and compile-time inputs that
# reach consumers. A fresh extraction keeps the checkout out of the test.
set -euo pipefail
cd "$(dirname "$0")/.."
target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json, sys
print(json.load(sys.stdin)["target_directory"])
')
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')
cargo package --locked -p fbx-rs --all-features
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
tar -xmzf "$target/package/fbx-rs-$version.crate" -C "$tmp"
cd "$tmp/fbx-rs-$version"
test -f tests/inline_materials.rs
test -f tests/deformed_positions.rs
test -f tests/dq_skinning.rs
test -f tests/fixtures/dq-pivot.fbx
test -f tests/authored_metadata.rs
test -f tests/nurbs.rs
test -f examples/nurbs.rs
test -f examples/constraints.rs
test -f examples/skin_pose.rs
test -f docs/SKINNING.md
test -f tests/constraints.rs
test -f tests/constraint_solver.rs
test -f tests/constraint_direction.rs
test -f docs/CONSTRAINTS.md
cargo run --locked -p fbx-rs --target-dir "$target" --example constraints -- --bake
cargo run --locked -p fbx-rs --target-dir "$target" --example constraints -- --bake --arm
cargo run --locked -p fbx-rs --target-dir "$target" --example skin_pose
cargo test --locked -p fbx-rs --all-features --target-dir "$target"
