#!/usr/bin/env bash
# Linux x86_64. Keep all source trees and build products outside the Typst checkout.
set -euo pipefail
mkdir -p "$1"
cd "$1"
engines=$PWD
fetch() {
  if ! test -d "$1/.git"; then
    git init -q "$1"
    git -C "$1" fetch --depth=1 "https://github.com/lihongjie0209/$1.git" "$2"
    git -C "$1" checkout --detach FETCH_HEAD
  fi
  test "$(git -C "$1" rev-parse HEAD)" = "$2"
  git -C "$1" diff --quiet HEAD --
}
fetch opencalc 0efa6f6198f279a48f9e09a43c6b645d6576c5b5
fetch opendoc 60849afc874448ee7fea8fedfd4e5e714e9ef5c9
download() {
  curl -fLsS --retry 3 "$1" -o "$2"
  echo "$3  $2" | sha256sum -c -
}
download https://registry.npmjs.org/pdfjs-dist/-/pdfjs-dist-6.5.438.tgz pdfjs.tgz 7461aefcd27c4ef0dd76f9ca5760f09466eb6b3f934432670c12132e7b3d6faa
fonts=https://raw.githubusercontent.com/google/fonts/main/ofl/notosanssc
download "$fonts/NotoSansSC%5Bwght%5D.ttf" cjk.ttf a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da
download "$fonts/OFL.txt" OFL.txt 1c05c68c34f9708415aada51f17e1b0092d2cea709bf4a94cd38114f9e73d7d9
math=https://raw.githubusercontent.com/google/fonts/main/ofl/notosansmath
download "$math/NotoSansMath-Regular.ttf" math.ttf 3f495fe933c06786e4d5f6d86b8ee70b6753a68ee3b9d87528726de0f6e2c47d
download "$math/OFL.txt" math-OFL.txt 403a95275b469061b7d4371c328e0ada3bc7d63328abe2e88aad5cd243b2fe21
bindgen() {
  download "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.$1/wasm-bindgen-0.2.$1-x86_64-unknown-linux-musl.tar.gz" "$1.tgz" "$2"
  mkdir -p "$1"
  tar xzf "$1.tgz" -C "$1" --strip-components=1
}
bindgen 126 064948d58e2d6c0a745216477a639ba696216d6309aaa902939d1b865b1d869d
bindgen 129 82d12bb940e2d4e72e0d5605387fc1b8ca179044e012b620f0ce4e7440e8320e
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=s
build() (
  cd "$1"
  export CARGO_TARGET_DIR="$engines/target-$1"
  cargo +1.96.0 build --locked --release --target wasm32-unknown-unknown -p "$2" "${@:5}"
  "$engines/$3/wasm-bindgen" --target web --out-dir "$4" "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/${2//-/_}.wasm"
)
build opencalc casual-calc-wasm 126 webapp/pkg
build opendoc opendoc-viewer 129 packages/opendoc-viewer/pkg --features wasm,core-fonts,pdf
# Mirror the viewer package's font inventory, including redistribution notices.
fonts=opendoc/crates/casual-doc-layout/fonts
out=opendoc/packages/opendoc-viewer/pkg/fonts
mkdir -p "$out/LICENSES"
cp "$fonts"/{Carlito,Caladea,Roboto}-{Regular,Bold,Italic,BoldItalic}.ttf "$out/"
cp "$fonts"/{NotoEmoji-Variable,NotoSansSymbols2-Subset}.ttf "$out/"
cp "$fonts"/liberation/Liberation{Serif,Mono}-{Regular,Bold,Italic,BoldItalic}.ttf "$out/"
cp "$fonts"/LICENSES/*.txt "$out/LICENSES/"
cp "$fonts/README.md" "$out/"
