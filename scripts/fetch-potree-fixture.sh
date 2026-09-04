#!/usr/bin/env bash
# Downloads the Potree compatibility fixture and converts it with
# PotreeConverter 2.1.2 (the last Linux release) into
# tests/fixtures/external/lion.octree. Everything it writes is gitignored.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
external="$repo_root/tests/fixtures/external"
mkdir -p "$external"

laz_url="https://raw.githubusercontent.com/potree/potree/develop/pointclouds/lion_takanawa.copc.laz"
laz="$external/lion_takanawa.copc.laz"
if [ -f "$laz" ]; then
    echo "point cloud already downloaded"
else
    echo "downloading lion_takanawa.copc.laz"
    curl -L --fail -o "$laz" "$laz_url"
fi

zip_url="https://github.com/potree/PotreeConverter/releases/download/2.1.2/PotreeConverter_2.1.2_x64_linux.zip"
zip="$external/PotreeConverter_2.1.2_x64_linux.zip"
if [ -f "$zip" ]; then
    echo "PotreeConverter archive already downloaded"
else
    echo "downloading PotreeConverter 2.1.2"
    curl -L --fail -o "$zip" "$zip_url"
fi

tool_dir="$external/PotreeConverter_2.1.2_x64_linux"
if [ ! -d "$tool_dir" ]; then
    echo "unpacking PotreeConverter"
    unzip -q -o "$zip" -d "$tool_dir"
fi

exe="$(find "$tool_dir" -type f -name PotreeConverter | head -n 1)"
if [ -z "$exe" ]; then
    echo "PotreeConverter binary not found under $tool_dir" >&2
    exit 1
fi
chmod +x "$exe"

out="$external/lion.octree"
if [ -f "$out/metadata.json" ]; then
    echo "fixture already converted: $out"
    exit 0
fi
echo "converting fixture with $exe"
"$exe" "$laz" -o "$out"
echo "fixture ready: $out"
echo "run: cargo test -p cirrus-core --test potree_compat -- --ignored"
