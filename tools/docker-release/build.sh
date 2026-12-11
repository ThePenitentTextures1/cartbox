#!/bin/sh
# Runs inside the container: builds the H700 card tree from the committed state of /src
# and zips it into /out, the same steps as the build job in .github/workflows/release.yml.
set -eu

name="$1"
ref="$2"
out="slot-${name}"
zip="${out}-h700.zip"

git config --global --add safe.directory '*'
# /work lives in a Docker volume, so vendored cores and cargo output survive between runs.
[ -d /work/.git ] || git init -q /work
cd /work
git fetch -q --force /src "$ref"
git checkout -q -f --detach FETCH_HEAD
git clean -fdq
echo "Building $(git rev-parse --short HEAD) as ${out}"

task dist:device OUT="$out"

file "$out/System/slot" | grep -q aarch64
file "$out/System/mgba_libretro.so" | grep -q aarch64
file "$out/System/gpsp_libretro.so" | grep -q aarch64
file "$out/System/gambatte_libretro.so" | grep -q aarch64
test -x "$out/System/slot"

rm -f "$zip"
zip -qry "$zip" "$out"
cp "$zip" "/out/$zip"
echo "Wrote /out/$zip"
