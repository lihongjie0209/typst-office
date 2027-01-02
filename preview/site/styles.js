// A layout patch changes only presentation. The Rust side excludes formula,
// data and structure changes; never accept a mixed batch from SDK callers.
export function patchLayout(changes, editor, wasm, sheetCount) {
  const valid = (n,max) => Number.isInteger(n) && n>0 && n<=max
  if (!changes.length || changes.length>256 || !wasm.session_read_only()) return false
  const edits=[]
  for (const {sheet,layout,index,size,row,col,color} of changes) {
    if (!valid(sheet,sheetCount)) return false
    const s=sheet-1
    if (layout==='width' && valid(index,16384) && Number.isFinite(size) && size>=1 && size<=255) {
      edits.push(()=>{
        wasm.session_set_col_width_chars_range(s,index-1,index-1,size)
        return wasm.session_col_width(s,index-1)===Math.round(size*7+5)
      })
    } else if (layout==='height' && valid(index,1048576) && Number.isFinite(size) && size>=6 && size<=409.5) {
      edits.push(()=>{
        wasm.session_set_row_height_points_range(s,index-1,index-1,size)
        return wasm.session_row_height_points(s,index-1)===Math.round(size*20)/20
      })
    } else if (layout==='fill' && valid(row,1048576) && valid(col,16384) &&
               typeof color==='string' && /^[A-F0-9]{6}$/.test(color)) {
      edits.push(()=>{
        wasm.session_set_fill(s,row-1,col-1,row-1,col-1,color,-1,0)
        const {bg}=JSON.parse(wasm.session_cell_format(s,row-1,col-1))
        return bg?.toUpperCase()===color
      })
    } else return false
  }
  try {
    wasm.session_clear_history()
    wasm.session_set_read_only(false)
    try {
      for (const edit of edits) if (!edit()) throw Error('Layout did not round-trip')
    } catch (err) {
      while (wasm.session_can_undo()) wasm.session_undo()
      throw err
    } finally {
      wasm.session_set_read_only(true)
      wasm.session_clear_history()
      editor.markSaved()
    }
    editor.invalidateGrowth()
    editor.relayout()
    editor.draw()
    return wasm.session_read_only()
  } catch {
    return false
  }
}
