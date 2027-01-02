// Read-only Office preview regression tests. See README.md for inputs and baselines.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const [fixtures, docDir, calcDir] = process.argv.slice(2);
if (process.argv.length !== 5 || !process.env.CJK_FONT) {
  console.error("Usage: CJK_FONT=font.ttf node tests/preview/run.mjs fixturesDir docPackageDir calcPackageDir");
  process.exit(2);
}
const output = process.env.PREVIEW_RESULTS || "preview-results";
mkdirSync(output, { recursive: true });
const font = readFileSync(process.env.CJK_FONT);
const load = (dir, file) => import(pathToFileURL(join(dir, file)).href);
const version = dir => JSON.parse(readFileSync(join(dir, "package.json"))).version;
const { openDocument } = await load(docDir, "src/node.js");
const pkg = join(calcDir, "dist/pkg");
const calc = await load(pkg, "casual_calc_wasm.js");
await calc.default({ module_or_path: readFileSync(join(pkg, "casual_calc_wasm_bg.wasm")) });
assert.ok(calc.register_font(font), "OpenCalc rejected CJK_FONT");

const results = [];
async function test(file, check) {
  const result = { file, images: [], differences: [], manual: [] };
  results.push(result);
  try {
    await check(readFileSync(join(fixtures, file)), result);
  } catch (error) {
    result.error = String(error);
    console.error(file, error);
  }
}

function savePng(result, name, bytes) {
  const png = Buffer.from(bytes);
  assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
  assert.ok(png.readUInt32BE(16) > 0 && png.readUInt32BE(20) > 0);
  assert.equal(png.subarray(-8, -4).toString(), "IEND");
  writeFileSync(join(output, name), png);
  result.images.push(name);
}

// Reference page counts from desktop Word 16 on the packaged Office fixtures.
const pages = { chapters: 2, memo: 1, "table-header": 6, review: 1, "math-extended": 1 };
for (const [name, expected] of Object.entries(pages)) {
  await test(name + ".docx", async (bytes, result) => {
    const doc = await openDocument(bytes);
    try {
      doc.registerFallbackFont(font, ["Hani"]);
      if (process.env.MATH_FONT && doc.missingCodePoints().length) {
        doc.registerFallbackFont(readFileSync(process.env.MATH_FONT), ["Latn"]);
      }
      result.pages = doc.pageCount;
      assert.ok(doc.pageCount > 0);
      if (doc.pageCount !== expected) {
        result.differences.push(`Word has ${expected} page${expected === 1 ? "" : "s"}, viewer has ${doc.pageCount}`);
      }
      for (let i = 0; i < doc.pageCount; i++) {
        savePng(result, `${name}-${i + 1}.png`, doc.renderPagePng(i, { dpi: 96 }));
      }
      const text = doc.text();
      result.missing = doc.missingCodePoints().map(c => "U+" + c.toString(16).toUpperCase());
      switch (name) {
        case "chapters":
          assert.deepEqual(doc.outline().map(h => h.text), ["Preface", "Results", "Notes"]);
          assert.match(doc.pageText(0), /Preface/);
          assert.match(doc.pageText(1), /Results[\s\S]*Notes/);
          result.manual.push("Verify footer labels i and 1. Body text excludes page fields.");
          break;
        case "memo":
          assert.match(text, /季度经营数据复核单[\s\S]*审批记录[\s\S]*负责人/);
          result.manual.push("Check logo placement and signature block on the first page.");
          break;
        case "table-header":
          if (process.env.PREVIEW_STRICT) {
            const rendered = [];
            result.rowCounts = [];
            for (let i = 0; i < doc.pageCount; i++) {
              const page = doc.pageText(i);
              const rows = page.match(/Item \d+/g) || [];
              if (rows.length) assert.match(page, /^Name\s+Cost/);
              else {
                // The trailing paragraph belongs outside the table.
                assert.equal(i, doc.pageCount - 1);
                assert.equal(page.trim(), "Tail");
              }
              result.rowCounts.push(rows.length);
              rendered.push(...rows);
            }
            if (result.rowCounts.join() !== "7,7,7,7,7,5") {
              result.differences.push(`Rows per page: Word 7,7,7,7,7,5, viewer ${result.rowCounts.join()}`);
            }
            assert.deepEqual(rendered, Array.from({ length: 40 }, (_, i) => "Item " + i));
          }
          assert.deepEqual(text.match(/Item \d+/g), Array.from({ length: 40 }, (_, i) => "Item " + i));
          assert.match(text, /Tail/);
          result.manual.push("Check repeated Name and Cost headers on continuation pages.");
          break;
        case "review":
          assert.match(text, /经营概况[\s\S]*270[\s\S]*152[\s\S]*核对说明/);
          assert.deepEqual(result.missing, [], "Missing characters with the supplied CJK font");
          break;
        case "math-extended":
          assert.match(text, /Editable equation structures/);
          if (process.env.PREVIEW_STRICT) assert.deepEqual(result.missing, []);
          if (result.missing.length) result.differences.push("Missing math glyphs");
          result.manual.push("Inspect the six equation layouts including braces and delimiters.");
          break;
      }
    } finally {
      doc.free();
    }
  });
}

function workbook(name, names, check) {
  return test(name + ".xlsx", (bytes, result) => {
    savePng(result, name + ".png", calc.render_xlsx(bytes, 1100, 600, 96));
    calc.session_open(bytes);
    result.sheets = JSON.parse(calc.session_sheet_names());
    assert.deepEqual(result.sheets, names);
    check(result);
  });
}

function cells(sheet) {
  const data = JSON.parse(calc.session_cells(sheet, 0, 0, 7, 6));
  return Object.fromEntries(data.map(({ r, c, t }) => [String.fromCharCode(65 + c) + (r + 1), t]));
}

await workbook("overview", ["Orders", "Summary"], result => {
  const [picture] = JSON.parse(calc.session_images(0));
  assert.deepEqual([picture.r0, picture.c0], [0, 5]);
  const [chart] = JSON.parse(calc.session_chart_defs(0));
  assert.equal(chart.kind, "column");
  assert.equal(chart.series[0].dataLabels, true);
  assert.equal(chart.series[1].kind, "line");
  assert.equal(chart.series[1].secondaryAxis, true);
  const [pivot] = JSON.parse(calc.session_pivots(1));
  assert.deepEqual([pivot.rows.length, pivot.values.length], [2, 3]);
  const { C6, D6, E6 } = cells(1);
  assert.deepEqual([C6, D6, E6], ["200", "50", "114"]);
  // The display list stores line boxes in twips and font sizes in points.
  const { items } = JSON.parse(calc.session_chart_items(0, 0, 0, 0, 7200, 4320));
  const labels = items.filter(item => item.text).map(item => item.text);
  assert.ok(labels.some(t => t.content === "Orders") && labels.some(t => t.content === "City"));
  if (process.env.PREVIEW_STRICT) {
    const tick = labels.find(t => t.content === "50");
    assert.ok(tick && tick.rect.x + tick.rect.w <= 7200, "Clipped secondary axis tick");
  }
  result.chartScale = labels.map(t => t.font_pt * 20 / t.rect.h);
  if (result.chartScale.some(scale => !(Math.abs(scale - 1) < 0.01))) {
    result.differences.push("Chart text size differs from its line box");
    if (process.env.PREVIEW_STRICT || process.env.PREVIEW_REQUIRE_CHART_SCALE === "1") assert.fail("Unexpected chart scale");
  }
  result.manual.push("Check data labels, axis titles, series colours and logo.");
});

await workbook("ledger", ["季度核对"], result => {
  const { A1, B6, E6 } = cells(0);
  assert.equal(A1, "区域经营明细（万元）");
  assert.deepEqual([Number(B6), Number(E6)], [270, 152]);
  const { area, titles } = JSON.parse(calc.session_print_scope(0));
  result.printScope = { area, titles };
  if (!area.replaceAll("$", "").endsWith("A1:E6") || !titles.replaceAll("$", "").endsWith("1:3")) {
    result.differences.push("Expected print area A1:E6 and title rows 1:3");
    if (process.env.PREVIEW_STRICT) assert.fail("Unexpected print scope");
  }
});

await workbook("types", ["Dates & values", "Merges"], () => {
  assert.deepEqual(JSON.parse(calc.session_frozen(0)), { rows: 1, cols: 1 });
  const { A2, C2, E2, A4, F4, A5, B5 } = cells(0);
  assert.deepEqual([A2, C2, E2, A4, F4], ["00123", "TRUE", "2024-02-29", "=1+2", "00001111222233334444"]);
  assert.deepEqual([A5, B5], ["119.75", "0"]);
  const [merge] = JSON.parse(calc.session_merges(1));
  assert.deepEqual([merge.r0, merge.c0, merge.r1, merge.c1], [0, 0, 1, 1]);
});

await workbook("matrix", ["Data", "Summary", "About"], () => {
  const [pivot] = JSON.parse(calc.session_pivots(1));
  assert.deepEqual([pivot.rows.length, pivot.cols.length], [2, 2]);
  assert.equal(cells(1).G8, "75");
  assert.equal(JSON.parse(calc.session_hyperlink_cells(2, 0, 0, 0, 0)).length, 1);
  assert.equal(JSON.parse(calc.session_comments(2, 0, 0, 0, 0)).length, 1);
});

const failed = results.filter(r => "error" in r).length;
const summary = {
  doc: version(docDir), calc: version(calcDir), tests: results.length, failed,
  differences: results.reduce((n, r) => n + r.differences.length, 0),
};
writeFileSync(join(output, "report.json"), JSON.stringify({ ...summary, results }, null, 2) + "\n");
console.log(JSON.stringify(summary));
if (failed) process.exitCode = 1;
