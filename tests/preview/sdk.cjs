// Exercise an installed npm tarball from a blank page on the Rust preview server.
const assert = require('node:assert/strict')
const { once } = require('node:events')
const { spawn } = require('node:child_process')
const { resolve } = require('node:path')
const { chromium } = require('playwright-core')

const html = `<!doctype html><meta charset="utf-8"><link rel="icon" href="data:,">
  <style>body{display:flex}div{width:600px;height:720px}</style>
  <div id="left"></div><div id="right"></div>`

async function test() {
  assert.equal(process.argv.length,3,'Usage: node tests/preview/sdk.cjs <installed package directory>')
  const root = resolve(process.argv[2], 'site')
  const requests = new Set()
  const errors = []
  assert.ok(process.env.PREVIEW_BIN,'PREVIEW_BIN must point to the preview executable')
  const port = '4730'
  const origin = 'http://127.0.0.1:' + port
  const server = spawn(process.env.PREVIEW_BIN,['--site',root],{
    env:{...process.env,PORT:port},stdio:['ignore','pipe','inherit'],
  })
  const exited = once(server,'exit')
  let browser
  const timeout = setTimeout(() => {
    console.error('SDK regression timed out')
    process.exitCode = 1
    server.kill()
    browser?.close()
  },90000)
  try {
    await Promise.race([once(server.stdout,'data'),exited.then(()=>{throw Error('Preview server stopped')})])
    browser = await chromium.launch({executablePath:process.env.CHROME})
    const page = await browser.newPage({viewport:{width:1280,height:800}})
    page.on('pageerror', error => errors.push(error.message))
    page.on('response', response => {
      if (response.status() >= 400) errors.push('Missing packaged file: ' + response.url())
    })
    await page.route('**/*', route => {
      const url = new URL(route.request().url())
      if (url.origin === origin) {
        if (url.pathname === '/') return route.fulfill({contentType:'text/html',body:html})
        requests.add(url.pathname)
        return route.continue()
      }
      errors.push('External request: ' + url.href)
      return route.abort()
    })
    await page.goto(origin)
    await page.evaluate(async () => {
      const {createPreview} = await import('/index.js')
      window.a = createPreview(document.querySelector('#left'))
      window.b = createPreview(document.querySelector('#right'))
      window.sampleBytes = async name => (await fetch('/samples/' + name)).arrayBuffer()
    })
    const engines = () => [...new Set([...requests].map(path =>
      path.match(/^\/assets\/(pdf|doc|calc)\//)?.[1]).filter(Boolean))].sort()
    assert.deepEqual(engines(),[])
    const pdf = await page.evaluate(async () => {
      const bytes = await sampleBytes('report.pdf')
      const opened = await a.open('report.pdf',bytes)
      await a.goToPage(2)
      await a.setZoom(1.25)
      const refreshed = await a.refresh(new Uint8Array(bytes))
      return [opened.format,opened.pageCount,refreshed.page,refreshed.zoom,bytes.byteLength > 0]
    })
    assert.deepEqual(pdf,['pdf',2,2,1.25,true])
    assert.deepEqual(engines(),['pdf'])
    const word = await page.evaluate(async () => {
      const bytes = await sampleBytes('chapters.docx')
      const stale = b.open('old.docx',new Blob([bytes]))
      const current = b.open('chapters.docx',new Blob([bytes]))
      const [ignored, state] = await Promise.all([stale,current])
      return [ignored,state.name,state.pageCount,a.state.page]
    })
    assert.deepEqual(word,[null,'chapters.docx',2,2])
    assert.deepEqual(engines(),['doc','pdf'])
    const navigation = await page.evaluate(async () => {
      // A queued navigation must use the last accepted Word revision.
      const stale = b.refresh(await sampleBytes('table-header.docx'))
      const jumped = b.goToPage(2)
      const [ignored, second] = await Promise.all([stale,jumped])
      const continuous = await b.setContinuous(true)
      await b.goToPage(1)
      const single = await b.setContinuous(false)
      return [ignored,second.pageCount,second.page,continuous.continuous,single.page,
        document.querySelectorAll('#right canvas').length]
    })
    assert.deepEqual(navigation,[null,2,2,true,1,1])
    const recovered = await page.evaluate(async () => {
      let rejected = false
      try { await a.open('broken.pdf',new Uint8Array([1,2,3])) } catch { rejected = true }
      const previous = a.state.name
      await a.goToPage(1)
      return [rejected,previous,a.state.page,b.state.format]
    })
    assert.deepEqual(recovered,[true,'report.pdf',1,'docx'])

    await page.evaluate(async () => {
      const [first,second] = await Promise.all([sampleBytes('overview.xlsx'),sampleBytes('types.xlsx')])
      await Promise.all([a.open('overview.xlsx',first),b.open('types.xlsx',second)])
    })
    assert.deepEqual(engines(),['calc','doc','pdf'])
    const sheet = id => page.frameLocator('#' + id + ' iframe').locator('opencalc-sheet')
      .evaluate(async el => {
        const wasm = (await el.ready).wasmApi()
        return [wasm.session_read_only(), JSON.parse(wasm.session_sheet_names())[0]]
      })
    assert.deepEqual(await sheet('left'),[true,'Orders'])
    assert.deepEqual(await sheet('right'),[true,'Dates & values'])
    await page.evaluate(async () => {
      await a.open('matrix.xlsx',await sampleBytes('matrix.xlsx'))
    })
    assert.deepEqual(await sheet('left'),[true,'Data'])
    assert.deepEqual(await sheet('right'),[true,'Dates & values'])
    await page.evaluate(() => { a.destroy(); a.destroy() })
    assert.equal(await page.locator('#left iframe').count(),0)
    assert.deepEqual(await sheet('right'),[true,'Dates & values'])
    const superseded = await page.evaluate(async () => {
      const pending = b.open('report.pdf',await sampleBytes('report.pdf'))
      b.destroy()
      return pending
    })
    assert.equal(superseded,null)
    assert.equal(await page.locator('iframe, canvas').count(),0)
    assert.deepEqual(errors,[])
    console.log('Installed SDK passed lazy loading, recovery, workbook isolation and teardown')
  } finally {
    clearTimeout(timeout)
    server.kill()
    await browser?.close()
    await exited
  }
}

test().catch(error=>{console.error(error);process.exitCode=1})
