// End-to-end acceptance for the embedded compiler. Timings include the file
// watcher, transport and browser commit. Do not gate CI on machine speed.
const assert = require('node:assert/strict')
const {spawn} = require('node:child_process')
const {once} = require('node:events')
const {mkdirSync,mkdtempSync,readdirSync,rmSync,writeFileSync} = require('node:fs')
const {tmpdir} = require('node:os')
const {join} = require('node:path')
const {performance} = require('node:perf_hooks')
const {createInterface} = require('node:readline')
const {setTimeout:delay} = require('node:timers/promises')
const {chromium} = require('playwright-core')

async function viewValue(page,format) {
  if (format!=='xlsx') return page.locator('main canvas').evaluate(c=>c.toDataURL())
  const grid=page.frameLocator('main iframe:visible').locator('opencalc-sheet')
  return grid.evaluate(async el=>{
    const api=(await el.ready).wasmApi()
    if (!api.session_read_only()) throw Error('Workbook is writable')
    return Number(api.session_cell_input(0,0,0))
  })
}

async function exercise(browser,format) {
  const dir=mkdtempSync(join(tmpdir(),'typst memory-'))
  const main=join(dir,'main.typ')
  const body=join(dir,'body.typ')
  const source=n=>format==='xlsx'
    ? `#excel.workbook(excel.sheet("Data",excel.row(${n})))`
    : 'Revision '+n
  writeFileSync(main,'#include "body.typ"')
  writeFileSync(body,source(10))
  const server=spawn(process.env.PREVIEW_BIN,[main,'--memory','--format',format,'--port','0'],{
    // Force a hard failure if this path still invokes typst watch.
    env:{...process.env,TYPST_BIN:join(dir,'no-external-compiler')},
    stdio:['ignore','pipe','pipe'],
  })
  const lines=createInterface({input:server.stdout})
  const exited=once(server,'exit')
  let page, diagnostics=''
  server.stderr.on('data',data=>{diagnostics=(diagnostics+data).slice(-2000)})
  const notices=[], requests=[], png=[], errors=[]
  async function notification(start,match) {
    const timeout=performance.now()+20000
    while (performance.now()<timeout) {
      const found=notices.slice(start).find(match)
      if (found) return found
      await delay(10)
    }
    assert.fail('Missing WebSocket notification after '+JSON.stringify(notices.slice(start)))
  }
  try {
    const [url]=await Promise.race([
      once(lines,'line',{signal:AbortSignal.timeout(20000)}),
      exited.then(()=>{throw Error('Server stopped during startup')}),
    ])
    page=await browser.newPage()
    page.setDefaultTimeout(20000)
    page.on('pageerror',error=>errors.push(error.message))
    page.on('request',req=>requests.push(new URL(req.url()).pathname))
    page.on('response',response=>{
      if (new URL(response.url()).pathname==='/page' && response.ok()) {
        png.push(response.headers()['content-type'])
      }
    })
    page.on('websocket',socket=>{
      if (new URL(socket.url()).pathname!=='/events') return
      socket.on('framereceived',({payload})=>{
        try { notices.push({...JSON.parse(payload.toString()),received:performance.now()}) }
        catch { errors.push('Non-JSON WebSocket frame') }
      })
    })
    await page.goto(url)
    await page.waitForFunction(name=>document.querySelector('#name').textContent===name,'main.'+format)
    await page.selectOption('.typst-source select','body.typ')
    const ok=msg=>msg.version && !msg.error
    let revision=await notification(0,ok)
    const initial=revision.version
    const snapshot=async ()=> (await page.request.get(new URL('/revision',url).href)).json()
    assert.equal((await snapshot()).version,initial)
    let value=await viewValue(page,format)
    if (format==='xlsx') assert.equal(value,10)

    // Allow any overlapping initial connection and first fetch to settle.
    await delay(300)
    const count=()=>requests.filter(path=>path==='/revision').length
    const idle=count()
    await delay(850)
    assert.equal(count(),idle,'HTTP polling continued after WebSocket connection')

    const samples=[]
    async function edit(n) {
      const from=notices.length
      const start=performance.now()
      writeFileSync(body,source(n))
      const next=await notification(from,msg=>ok(msg) && msg.version!==revision.version)
      await page.waitForFunction(text=>document.querySelector('.source-lines').textContent===text,source(n))
      const visible=performance.now()
      const current=await viewValue(page,format)
      if (format==='xlsx') assert.equal(current,n)
      else assert.ok(current!==value,'Page pixels did not change')
      if (format==='pdf') assert.ok(png.length>0,'No native page rendered')
      assert.equal((await snapshot()).version,next.version,'Push and snapshot disagree')
      value=current
      revision=next
      return {notifyMs:Math.round(next.received-start),commitMs:Math.round(visible-start)}
    }
    for (const n of [11,12,13]) samples.push(await edit(n))
    const from=notices.length
    writeFileSync(body,'#undefinedFunction()')
    const failure=await notification(from,msg=>msg.error)
    assert.match(failure.error,/undefinedFunction/)
    assert.ok(await viewValue(page,format)===value,'Compiler error replaced the last good preview')
    assert.equal(failure.version,revision.version)
    assert.equal((await snapshot()).version,revision.version)
    const recovery=await edit(14)
    if (format==='pdf') {
      assert.ok(png.every(mime=>mime==='image/png'))
      assert.ok(!requests.includes('/output'),'Native preview downloaded the full PDF')
      const stale=new URL('/page',url)
      stale.search=new URLSearchParams({version:initial,page:1,scale:1}).toString()
      assert.equal((await page.request.get(stale.href)).status(),409)
      // Export on explicit request is still supported.
      const pdf=await page.request.get(new URL('/output',url).href)
      assert.equal((await pdf.body()).subarray(0,5).toString(),'%PDF-')
      assert.equal(pdf.headers().etag,'"'+revision.version+'"')
      assert.ok(!requests.some(path=>path.endsWith('/pdf.js') || path.includes('/assets/pdf/')))
    }
    assert.deepEqual(readdirSync(dir).sort(),['body.typ','main.typ'])
    assert.deepEqual(errors,[])
    const report={format,samples,recovery}
    console.log('Embedded watch passed',JSON.stringify(report))
    return report
  } catch (error) {
    console.error(format,diagnostics,notices.slice(-5),requests.slice(-8))
    throw error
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
    const results=[]
    for (const format of ['pdf','docx','xlsx']) results.push(await exercise(browser,format))
    if (process.env.PREVIEW_RESULTS) {
      mkdirSync(process.env.PREVIEW_RESULTS,{recursive:true})
      writeFileSync(join(process.env.PREVIEW_RESULTS,'memory.json'),JSON.stringify(results,null,2)+'\n')
    }
  } finally {
    await browser.close()
  }
}
run().catch(err=>{console.error(err);process.exitCode=1})
