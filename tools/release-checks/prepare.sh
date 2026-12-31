#!/usr/bin/env bash
set -euo pipefail
mkdir -p seeds/legacy
base=https://raw.githubusercontent.com/ufbx/ufbx/29903ab594e6c569e41ec1bf683aff23a5356116/data
while read -r hash file; do
    curl -fsSL --retry 4 "$base/$file" -o "seeds/legacy/$file"
    test "$(git hash-object "seeds/legacy/$file")" = "$hash"
done < tools/release-checks/fixtures.txt
for target in $TARGETS; do
    dir="seeds/$target"
    mkdir -p "$dir"
    if [[ $target == cache_read ]]; then
        printf '%s\n' "$PWD"/seeds/legacy/*.fbx > seeds/paths
        FBX_CACHE_CORPUS_PATHS="$PWD/seeds/paths" FBX_CACHE_SEED_DIR="$PWD/$dir" \
          cargo test --locked -p fbx-rs --test scene_cache sidecar_round_trips_bit_exact -- --exact
    else
        python3 fuzz/make_legacy_seeds.py "$dir"
        cp tests/fixtures/*.fbx seeds/legacy/*.fbx "$dir/"
    fi
    test "$(find "$dir" -type f | wc -l)" -gt 0
done
