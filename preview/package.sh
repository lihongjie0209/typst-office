#!/usr/bin/env bash
# Stage only viewer files. Include locally built assets even when gitignored.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p "${1:?Supply a package output directory}"
out=$(realpath "$1")
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
test -s site/assets/doc/pkg/opendoc_viewer_bg.wasm
test -s site/assets/calc/editor.core.js
test -s site/assets/pdf/build/pdf.min.mjs
test -s site/samples/report.pdf
cp -R site package.json README.md ../LICENSE ../NOTICE "$stage/"
(cd "$stage" && npm pack --ignore-scripts --pack-destination "$out" --silent)
