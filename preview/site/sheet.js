// OpenCalc has one engine per document. Each workbook lives in its own frame.
import './assets/calc/embed.js'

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

async function patch(changes) {
  if (!sheetCount || !Array.isArray(changes) || changes.length > 256) return false
  if (wasm.session_calculation_mode() !== 'auto' || wasm.session_needs_recalculation()) return false
  if (!changes.length) return true
  try {
    const edits = []
    for (const { sheet, row, col, value } of changes) {
      if (!validCell(sheet, row, col)) return false
      const text = typeof value === 'string'
      if (!text && !Number.isFinite(value)) return false
      const at = [sheet - 1, row - 1, col - 1]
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
        // WorkbookSession::edit walks the cached graph's transitive dirty
        // set, including cross-sheet and range references, synchronously.
        wasm.session_set_cell(...at, input)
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
