// Compare a live edit to a fresh open using the real watch process and WASM engines.
const assert = require('node:assert/strict')
const {spawn} = require('node:child_process')
const {once} = require('node:events')
const {mkdtempSync, rmSync, writeFileSync} = require('node:fs')
const {tmpdir} = require('node:os')
const {join} = require('node:path')
const {createInterface} = require('node:readline')
const {chromium} = require('playwright-core')

const count = 32
const pages = last => Array.from({length:count}, (_,i) =>
  i === count-1 ? last : 'Page '+(i+1)).join('\n#pagebreak()\n')

// Both cached and uncached formulas, a range sum, and a cross-sheet dependent.
const workbook = n => `#excel.workbook(
  excel.sheet("Data", excel.row(${n}, excel.formula("A1*2", result: ${2*n}), excel.formula("SUM(A1:B1)"))),
  excel.sheet("Totals", excel.row(excel.formula("Data!C1+1", result: ${3*n+1}))),
)`

async function checkWorkbook(page, edit) {
  const grid = page.frameLocator('main iframe:visible').locator('opencalc-sheet')
  const read = () => grid.evaluate(async el => {
    const api = (await el.ready).wasmApi()
    const values = (sheet, last) => JSON.parse(api.session_cells(sheet,0,0,0,last)).map(cell=>cell.gv)
    return [el.access, api.session_read_only(), api.session_can_undo(),
      api.session_cell_input(0,0,1), ...values(0,2), ...values(1,0)]
  })
  const ready = () => page.waitForFunction(()=>window.latest?.format === 'xlsx')
  await ready()
  assert.deepEqual(await read(),['view',true,false,'=A1*2',3,6,9,10])
  await grid.evaluate(el=>{ window.originalGrid = el })
  edit(workbook(4))
  await page.waitForFunction(()=>document.querySelector('.source-lines').textContent.includes('excel.row(4,'))
  assert.equal(await page.evaluate(()=>window.latest.updatedCells),1)
  assert.ok(await grid.evaluate(el=>el===window.originalGrid),'workbook was replaced')
  const patched = await read()
  assert.deepEqual(patched,['view',true,false,'=A1*2',4,8,12,13])
  await page.reload()
  await ready()
  assert.deepEqual(await read(),patched)
  console.log('XLSX updated one input in place and matched fresh formula results')
}

// Replace an expression, move its dependency, then resize and recolor cells.
// Compare each in-place result with a fresh load of the same package.
async function checkEdits(page,edit) {
  const grid=page.frameLocator('main iframe:visible').locator('opencalc-sheet')
  const read=()=>grid.evaluate(async el=>{
    const editor=await el.ready
    const api=editor.wasmApi()
    return [api.session_read_only(),api.session_can_undo(),editor.isDirty(),
      api.session_cell_input(0,0,1),JSON.parse(api.session_cells(0,0,0,0,3)).map(c=>c.gv),
      JSON.parse(api.session_cells(1,0,0,0,0))[0].gv]
  })
  const formula=(a,c,expr,cache)=>`#excel.workbook(
    excel.sheet("Data",excel.row(${a},excel.formula("${expr}",result:${cache}),${c},excel.formula("B1+10"))),
    excel.sheet("Totals",excel.row(excel.formula("Data!D1+100"))))`
  const layout=(w,h,color)=>`#excel.workbook(excel.sheet("Data",widths:(${w},18,18),heights:(${h},24),
    excel.row(excel.cell("Alpha",bold:true,fill-color:"#${color}"),"123",45),
    excel.row(excel.cell(1,fill-color:"#${color}"),"123",45)))`
  async function apply(source) {
    edit(source)
    await page.waitForFunction(text=>document.querySelector('.source-lines').textContent===text,
      source.replaceAll('\n',''))
  }
  const remember=()=>grid.evaluate(el=>{window.original=el})
  const retained=()=>grid.evaluate(el=>el===window.original)
  await apply(formula(3,4,'A1*2',6))
  await remember()
  await apply(formula(3,4,'C1*3',12))
  assert.ok(await retained())
  await apply(formula(10,4,'C1*3',12))
  assert.deepEqual(await read(),[true,false,false,'=C1*3',[10,12,4,22],122])
  await apply(formula(10,6,'C1*3',18))
  assert.ok(await retained())
  assert.deepEqual(await read(),[true,false,false,'=C1*3',[10,18,6,28],128])
  await apply(layout(16,20,'ABCDEF'))
  assert.ok(!await retained())
  await remember()
  await apply(layout(21,28,'FFAABB'))
  assert.ok(await retained())
  assert.equal(await page.evaluate(()=>window.latest.layoutChanges),4)
  const style=()=>grid.evaluate(async el=>{
    const editor=await el.ready
    const api=editor.wasmApi()
    return [api.session_col_width(0,0),api.session_row_height_points(0,0),
      JSON.parse(api.session_cell_format(0,0,0)).bg,api.session_read_only(),
      api.session_can_undo(),editor.isDirty()]
  })
  const patched=await style()
  await page.reload()
  await page.waitForFunction(()=>window.latest?.format==='xlsx')
  assert.deepEqual(await style(),patched)
  console.log('XLSX formula replacement and layout changes passed',patched)
}

async function checkPages(page, format, edit, append) {
  const at = n => page.waitForFunction(({n,count})=>
    document.querySelector('#pages').textContent===n+' / '+count,{n,count})
  const toggle = page.locator('#continuous')
  const stage = page.locator('main')
  const single = page.locator('main canvas')
  await at(1)
  await toggle.click()
  await page.waitForFunction(()=>document.querySelectorAll('main canvas').length>=2)
  assert.equal(await toggle.getAttribute('aria-pressed'),'true')
  assert.ok(await single.count()<=8,'first viewport retained too many canvases')
  await stage.evaluate(el=>{ el.scrollTop=el.scrollHeight })
  await at(count)
  const last = page.locator(`main [data-page="${count}"] canvas`)
  await last.waitFor()
  const before = await last.evaluate(c=>c.toDataURL())
  edit(pages(append ? 'Revised final page\n\nOne extra paragraph' : 'Revised final page'))
  await page.waitForFunction(()=>document.querySelector('.source-lines').textContent.includes('Revised final page'))
  await at(count)
  if (format==='docx') {
    const reused = await page.evaluate(()=>window.lastReuse)
    assert.ok(reused>0 && reused<count, 'expected Word to reuse a strict subset of pages, got '+reused)
    console.log('DOCX reused',reused,'of',count,'pages')
  }
  assert.equal(await toggle.getAttribute('aria-pressed'),'true')
  const updated = await last.evaluate(c=>c.toDataURL())
  assert.ok(before!==updated,'last page still shows the previous revision')
  assert.ok(await single.count()<=8,'last viewport retained too many canvases')
  assert.ok(await stage.evaluate(el=>el.scrollTop>el.scrollHeight*0.8),'viewport reset on refresh')
  await toggle.click()
  await page.waitForFunction(()=>document.querySelector('#continuous').getAttribute('aria-pressed')==='false'
    && document.querySelectorAll('main canvas').length===1)
  await at(count)
  await page.reload()
  await at(1)
  await page.locator(`[data-line="${2*count-1}"]`).click()
  await at(count)
  assert.ok(await single.evaluate(c=>c.toDataURL())===updated,'incremental image differs from fresh rendering')
  console.log(format.toUpperCase(),'virtual scrolling, refresh and full-render parity passed')
}

async function exercise(browser,format,fallback=false) {
  const dir=mkdtempSync(join(tmpdir(),'typst-incremental-'))
  const source=join(dir,'report.typ')
  const edit=text=>writeFileSync(source,text)
  edit(format==='xlsx' ? workbook(3) : pages('Original final page'))
  const args=[source,'--format',format,'--port','0']
  if (fallback) args.push('--memory')
  const server=spawn(process.env.PREVIEW_BIN,args,{
    stdio:['ignore','pipe','pipe'],
  })
  const exited=once(server,'exit')
  const lines=createInterface({input:server.stdout})
  let page, diagnostics=''
  server.stderr.on('data',data=>{diagnostics=(diagnostics+data).slice(-2000)})
  try {
    const [url]=await Promise.race([
      once(lines,'line',{signal:AbortSignal.timeout(15000)}),
      exited.then(()=>{throw Error('Preview process exited before startup')}),
    ])
    page=await browser.newPage({viewport:{width:1280,height:850}})
    const errors=[]
    page.on('pageerror',err=>errors.push(err.message))
    await page.addInitScript(()=>document.addEventListener('typst-render',({detail})=>{
      window.latest=detail
      if (detail.reusedPages>0) window.lastReuse=detail.reusedPages
    },true))
    if (fallback) await page.addInitScript(()=>{ window.WebSocket=undefined })
    await page.goto(url)
    if (format==='xlsx') {
      await checkWorkbook(page,edit)
      await checkEdits(page,edit)
    }
    else await checkPages(page,format,edit,fallback)
    assert.deepEqual(errors,[])
  } catch (err) {
    console.error(format,diagnostics)
    throw err
  } finally {
    lines.close()
    server.kill()
    await exited
    await page?.close()
    rmSync(dir,{recursive:true,force:true})
  }
}

async function run() {
  assert.ok(process.env.PREVIEW_BIN,'Set PREVIEW_BIN to the Rust preview server')
  const browser=await chromium.launch({executablePath:process.env.CHROME})
  try {
    for (const format of ['pdf','docx','xlsx']) await exercise(browser,format)
    // Add a paragraph in the embedded compiler with HTTP fallback.
    await exercise(browser,'docx',true)
  } finally {
    await browser.close()
  }
}
run().catch(err=>{console.error(err);process.exitCode=1})
