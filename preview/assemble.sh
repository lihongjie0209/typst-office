#!/usr/bin/env bash
# Assemble builds from our pinned OpenDoc and OpenCalc checkouts.
set -eu
cd "$(dirname "$0")"
engines=$(realpath "${1:?Pass the absolute engine workspace path}")
samples=$(realpath "${2:?Pass the Office fixture directory}")
doc="$engines/opendoc/packages/opendoc-viewer"
calc="$engines/opencalc"
(cd "$calc" && OPENCALC_WASM_DIR=webapp/pkg node sdk/build-packages.mjs)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/doc" "$stage/calc" "$stage/licenses"
cp -R "$doc"/{pkg,src,LICENSE,NOTICE} "$stage/doc/"
cp -R "$calc"/sdk/packages/sheet/dist/. "$stage/calc/"
# CJK pieces are requested dynamically and absent from the static dependency walk.
cp -R "$calc/webapp/fonts/cjk" "$stage/calc/fonts/"
cp "$calc/LICENSE" "$stage/calc/"
cp -R "$calc/crates/casual-calc-text/fonts/LICENSES" "$stage/licenses/calc"
cp "$calc"/webapp/fonts/cjk/OFL*.txt "$stage/licenses/"
cp "$engines/cjk.ttf" "$stage/"
cp "$engines/math.ttf" "$stage/"
cp "$engines/math-OFL.txt" "$stage/licenses/NotoSansMath.txt"
cp "$engines/OFL.txt" "$stage/licenses/NotoSansSC.txt"
mkdir -p "$stage/pdf"
tar xzf "$engines/pdfjs.tgz" --strip-components=1 -C "$stage/pdf" \
  package/LICENSE package/build/pdf{,.worker,.renderer}.min.mjs \
  package/cmaps package/standard_fonts package/wasm package/iccs
test -s "$stage/calc/editor.core.js"
test -s "$stage/doc/pkg/opendoc_viewer_bg.wasm"
mkdir -p site/samples
cp "$samples/report.pdf" "$samples"/{chapters,table-header,review}.docx "$samples"/{types,matrix,overview}.xlsx site/samples/
rm -rf site/assets
mv "$stage" site/assets
