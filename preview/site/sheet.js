// OpenCalc has one engine per document. Each workbook lives in its own frame.
import './assets/calc/embed.js'
import {patchLayout} from './styles.js'

const grid = document.querySelector('opencalc-sheet')
grid.chrome({ header: false, menubar: false, toolbar: false, formulabar: false, localePicker: false })

let editor, wasm
let sheetCount = 0
let jumping = false

function reportSelection() {
  if (jumping || !sheetCount) return
  const { sheet, sel } = editor.state
  window.onCell?.({ sheet: sheet + 1, row: sel.row + 1, col: sel.col + 1 })
}

async function open(bytes, name) {
  grid.inert = true
  sheetCount = 0
  try {
    if (!editor) {
      editor = await grid.ready
      wasm = editor.wasmApi()
      // A click on the current selection does not emit selectionChanged.
      let changed = false
      editor.canvas.addEventListener('pointerdown', () => { changed = false; }, true)
      editor.on('selectionChanged', () => {
        changed = true
        reportSelection()
      })
      editor.canvas.addEventListener('click', () => {
        if (!changed) reportSelection()
      })
    }
    await grid.configure({ access: 'view' })
    if (!await grid.open(bytes, name)) return false
    await grid.configure({ access: 'view' })
    if (!wasm.session_read_only()) return false
    editor.markSaved()
    sheetCount = JSON.parse(wasm.session_sheet_names()).length
    grid.inert = false
    editor.relayout()
    return true
  } catch (error) {
    console.warn('Cannot open workbook', error)
    return false
  }
}

function validCell(sheet, row, col) {
  return Number.isInteger(sheet) && sheet >= 1 && sheet <= sheetCount
    && Number.isInteger(row) && row >= 1 && row <= 1048576
    && Number.isInteger(col) && col >= 1 && col <= 16384
}

async function jump(sheet, row, col) {
  if (!validCell(sheet, row, col)) return false
  jumping = true
  try {
    editor.switchSheet(sheet - 1)
    editor.select(row - 1, col - 1)
    return true
  } finally {
    jumping = false
  }
}

// A literal text value can begin with "=". Check the cell's stored kind as
// well as its edit text so a rejected formula cannot become a text input.
function matchesFormula([sheet, row, col], expression) {
  return wasm.session_cell_input(sheet, row, col) === '=' + expression
    && JSON.parse(wasm.session_column_stats(sheet, row, col, row, col))?.types.formula === 1
}

async function patch(changes) {
  if (!sheetCount || !Array.isArray(changes) || changes.length > 256) return false
  if (wasm.session_calculation_mode() !== 'auto' || wasm.session_needs_recalculation()) return false
  if (!changes.length) return true
  if (changes[0]?.layout) return patchLayout(changes,editor,wasm,sheetCount)
  try {
    const edits = []
    for (const { sheet, row, col, value, formula, previousFormula } of changes) {
      if (!validCell(sheet, row, col)) return false
      const at = [sheet - 1, row - 1, col - 1]
      if (formula !== undefined || previousFormula !== undefined) {
        // Only the Rust service validates the complete local formula grammar.
        // Reject stale edits and noncanonical or ambiguous payloads early.
        if (value !== undefined || typeof previousFormula !== 'string'
            || typeof formula !== 'string' || !formula || formula.length > 8192
            || formula !== formula.trim() || formula.startsWith('=')
            || /[\[\]|\\{}\x00-\x1f]|\b(?:NOW|TODAY)\(/i.test(formula)
            || !matchesFormula(at, previousFormula)) return false
        edits.push({ at, kind: 'formula', value: formula, input: '=' + formula })
        continue
      }
      const text = typeof value === 'string'
      if (!text && !Number.isFinite(value)) return false
      const kind = text ? 'text' : 'number'
      if (wasm.session_cell_value_kind(...at) !== kind
          || wasm.session_cell_input(...at).startsWith('=')) return false
      // OpenCalc's quote prefix preserves leading zeros and prevents formulas.
      edits.push({ at, kind, value, input: text ? "'" + value : String(value) })
    }

    // Never yield to user input while the engine accepts writes. The shell
    // remains in view mode and no undo history survives this transaction.
    wasm.session_clear_history()
    wasm.session_set_read_only(false)
    try {
      for (const { at, kind, value, input } of edits) {
        // WorkbookSession::edit updates the dependency graph, then visits
        // dirty dependents (including ranges and cross-sheet references).
        wasm.session_set_cell(...at, input)
        if (kind === 'formula') {
          if (!matchesFormula(at, value) || wasm.session_cell_value_kind(...at) === 'error') {
            throw new Error('Formula did not round-trip')
          }
          continue
        }
        const actual = wasm.session_cell_input(...at)
        if (wasm.session_cell_value_kind(...at) !== kind
            || (kind === 'text' ? actual !== input : Number(actual) !== value)) {
          throw new Error('Cell value did not round-trip')
        }
      }
      if (wasm.session_needs_recalculation()) throw new Error('Recalculation incomplete')
    } catch (error) {
      while (wasm.session_can_undo()) wasm.session_undo()
      throw error
    } finally {
      wasm.session_set_read_only(true)
      wasm.session_clear_history()
      editor.markSaved()
    }
    // An edit on another sheet can still change the visible formula results.
    editor.invalidateGrowth()
    editor.draw()
    return wasm.session_read_only()
  } catch {
    // The host will reopen the complete workbook on any unsupported edit.
    return false
  }
}

window.viewer = { open, patch, jump }
