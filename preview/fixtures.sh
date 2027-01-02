#!/usr/bin/env bash
set -euo pipefail
cli=$(realpath "$1")
mkdir -p "$2"
cp preview/report.typ "$2/"
cp tests/office-code/*.typ tests/docx/{table-header,chapters,math-extended}.typ tests/xlsx/{types,matrix}.typ "$2/"
cd "$2"
"$cli" compile report.typ report.pdf
"$cli" compile mark.typ mark.png
for file in review.docx chapters.docx table-header.docx memo.docx math-extended.docx overview.xlsx ledger.xlsx types.xlsx matrix.xlsx; do
  "$cli" compile --office-strict "${file%.*}.typ" "$file"
done
