// Exercise the real CLI, including edits to an imported file.
const { chromium } = require('playwright-core')
const { spawn, spawnSync } = require('node:child_process')
const { once } = require('node:events')
const { mkdtempSync, writeFileSync, rmSync, readdirSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join } = require('node:path')
const assert = require('node:assert/strict')

const entry = process.env.PREVIEW_BIN
assert.ok(entry,'Set PREVIEW_BIN to the Rust preview server executable')
const workbook = name => `#excel.workbook(excel.sheet("${name}",excel.row("Total",3)))`

async function checkPages(page, edit, diagnostics) {
  const wait = text => page.waitForFunction(t=>document.querySelector('#pages').textContent===t,text)
  await wait('1 / 2')
  await page.selectOption('.typst-source select','body.typ')
  await page.click('[data-line="3"]')
  await wait('2 / 2')
  const box = await page.locator('article > div').boundingBox()
  assert.ok(box?.width>0 && box.height>0)
  await page.selectOption('.typst-source select','example.typ')
  await page.mouse.click(box.x+box.width/2,box.y+box.height/2)
  assert.equal(await page.inputValue('.typst-source select'),'body.typ')
  assert.equal(await page.getAttribute('.source-lines [aria-current]','data-line'),'3')
  const pixels = () => page.locator('main canvas').evaluate(c=>c.toDataURL())
  const old = await pixels()
  edit('First page\n#pagebreak()\nUpdated text')
  await page.waitForFunction(before=>document.querySelector('main canvas').toDataURL()!==before,old)
  await wait('2 / 2')
  const diff = await page.evaluate(()=>window.rendered)
  assert.ok(diff.updatedTiles>0 && diff.updatedTiles<diff.totalTiles)
  console.log(diff.format,diff.updatedTiles,'of',diff.totalTiles,'tiles updated')
  edit('Other page\n#pagebreak()\nUpdated text')
  await page.waitForFunction(()=>document.querySelector('.source-lines').textContent.includes('Other page'))
  const reused=await page.evaluate(()=>window.rendered)
  assert.equal(reused.updatedTiles,0)
  assert.ok(reused.skipped,diff.format+' did not reuse page')
  const latest = await pixels()
  edit('#undefinedFunction()')
  for (let i=0;i<50 && !diagnostics().includes('undefinedFunction');i++) await page.waitForTimeout(100)
  assert.match(diagnostics(),/undefinedFunction/)
  assert.ok(await pixels()===latest)
  edit('Short version')
  await wait('1 / 1')
}

async function checkWorkbook(page, edit) {
  const wait = async name => {
    const frame = page.frameLocator('main iframe:visible')
    await frame.getByText(name,{exact:true}).first().waitFor()
    const state = await frame.locator('opencalc-sheet').evaluate(async sheet=>{
      const wasm = (await sheet.ready).wasmApi()
      return [sheet.access,wasm.session_read_only(),JSON.parse(wasm.session_sheet_names())[0]]
    })
    assert.deepEqual(state,['view',true,name])
  }
  await wait('Orders')
  await page.selectOption('.typst-source select','body.typ')
  const frame=page.frameLocator('main iframe')
  const grid=frame.locator('opencalc-sheet')
  await grid.evaluate(el=>{ window.book=el })
  await page.click('[data-line="1"]',{position:{x:4,y:8}})
  await page.selectOption('.typst-source select','example.typ')
  await grid.evaluate(async el=>(await el.ready).select(0,1))
  await page.waitForFunction(()=>document.querySelector('.typst-source select').value==='body.typ')
  edit(workbook('Orders').replace(',3)',',8)'))
  await page.waitForFunction(()=>window.rendered.updatedCells===1)
  assert.deepEqual(await grid.evaluate(async el=>{
    const api=(await el.ready).wasmApi()
    return [window.book===el,api.session_read_only(),api.session_cell_input(0,0,1)]
  }),[true,true,'8'])
  edit(workbook('Updated'))
  await wait('Updated')
}

async function watch(browser, format) {
  const dir = mkdtempSync(join(tmpdir(),'preview watch-'))
  const main = join(dir,'example.typ')
  const source = join(dir,'body.typ')
  const edit = text => writeFileSync(source,text)
  writeFileSync(main,'#include "body.typ"')
  edit(format==='xlsx' ? workbook('Orders') : 'First page\n#pagebreak()\nSecond page')
  const args = format==='pdf' ? [] : ['--format',format]
  const temp = mkdtempSync(join(dir,'temp-'))
  const server = spawn(entry,[main,...args],{
    env:{...process.env, PORT:'4728', TMPDIR:temp, TMP:temp, TEMP:temp}, stdio:['ignore','pipe','pipe'],
  })
  let diagnostics = ''
  server.stderr.on('data', s => { diagnostics += s })
  const exited = once(server,'exit')
  let page
  try {
    await Promise.race([
      once(server.stdout,'data',{signal:AbortSignal.timeout(15000)}),
      exited.then(()=>{ throw Error(diagnostics) }),
    ])
    page = await browser.newPage()
    const errors = []
    page.on('pageerror', err=>errors.push(err.message))
    page.setDefaultTimeout(15000)
    await page.addInitScript(()=>document.addEventListener('typst-render',e=>window.rendered=e.detail,true))
    await page.goto('http://127.0.0.1:4728')
    if (format==='xlsx') await checkWorkbook(page,edit)
    else await checkPages(page,edit,()=>diagnostics)
    assert.equal(await page.textContent('#name'),'example.'+format)
    assert.deepEqual(readdirSync(dir).filter(f=>!f.startsWith('temp-')).sort(),['body.typ','example.typ'])
    assert.deepEqual(errors,[])
  } catch (error) {
    console.error(diagnostics.slice(-1500))
    throw error
  } finally {
    server.kill()
    await exited
    await page?.close()
    const leaked = readdirSync(temp)
    rmSync(dir,{recursive:true,force:true})
    assert.deepEqual(leaked,[])
  }
  console.log(format.toUpperCase()+' watch passed')
}

async function run() {
  const cli = (...args) => spawnSync(entry,args,{encoding:'utf8', timeout:5000})
  assert.match(cli('--help').stdout,/--format/)
  assert.ok(cli('example.typ','--format','invalid').status>0)
  assert.ok(cli('book.xlsx','--format','pdf').status>0)
  const browser = await chromium.launch({executablePath:process.env.CHROME})
  try {
    for (const format of ['pdf','docx','xlsx']) await watch(browser,format)
  } finally {
    await browser.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
