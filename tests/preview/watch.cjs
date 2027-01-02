// Exercise the real CLI, including edits to an imported file.
const { chromium } = require('playwright-core')
const { spawn } = require('node:child_process')
const { once } = require('node:events')
const { mkdtempSync, writeFileSync, rmSync, existsSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join } = require('node:path')
const assert = require('node:assert/strict')

async function watch() {
  const dir = mkdtempSync(join(tmpdir(),'preview watch-'))
  const main = join(dir,'example.typ')
  const source = join(dir,'body.typ')
  const edit = text => writeFileSync(source,text)
  writeFileSync(main,'#include "body.typ"')
  edit('First page\n#pagebreak()\nSecond page')
  const server = spawn(process.execPath,['preview/server.mjs',main],{
    env:{...process.env, PORT:'4728'}, stdio:['ignore','pipe','pipe'],
  })
  let browser, diagnostics = ''
  server.stderr.on('data', s => { diagnostics += s })
  const exited = once(server,'exit')
  try {
    await Promise.race([once(server.stdout,'data'), exited.then(()=>{ throw Error(diagnostics) })])
    browser = await chromium.launch({executablePath:process.env.CHROME})
    const page = await browser.newPage()
    const errors = []
    page.on('pageerror', err=>errors.push(err.message))
    page.setDefaultTimeout(15000)
    await page.goto('http://127.0.0.1:4728')
    const wait = text => page.waitForFunction(t=>document.querySelector('#pages').textContent===t,text)
    await wait('1 / 2')
    await page.click('#next')
    await wait('2 / 2')
    const pixels = () => page.locator('article canvas').evaluate(c=>c.toDataURL())
    const old = await pixels()
    edit('First page\n#pagebreak()\nUpdated text')
    await page.waitForFunction(before=>document.querySelector('article canvas').toDataURL()!==before,old)
    await wait('2 / 2')
    const latest = await pixels()
    edit('#undefinedFunction()')
    for (let i=0;i<50 && !diagnostics.includes('undefinedFunction');i++) await page.waitForTimeout(100)
    assert.match(diagnostics,/undefinedFunction/)
    assert.ok(await pixels()===latest)
    edit('Short version')
    await wait('1 / 1')
    assert.equal(await page.textContent('#name'),'example.pdf')
    assert.equal(existsSync(join(dir,'example.pdf')),false)
    assert.deepEqual(errors,[])
    console.log('PDF watch passed')
  } catch (error) {
    console.error(diagnostics.slice(-1500))
    throw error
  } finally {
    await browser?.close()
    server.kill()
    await exited
    rmSync(dir,{recursive:true,force:true})
  }
}
watch().catch(error=>{console.error(error);process.exitCode=1})
