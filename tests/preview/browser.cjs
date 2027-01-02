// Run after starting the Rust preview service. Use an isolated browser context.
const { chromium } = require('playwright-core')
const assert = require('node:assert/strict')
const { mkdirSync } = require('node:fs')

async function smoke() {
  const dir = process.env.PREVIEW_RESULTS || 'preview-results'
  mkdirSync(dir, {recursive:true})
  const browser = await chromium.launch({executablePath:process.env.CHROME})
  try {
    const page = await browser.newPage({viewport:{width:1280,height:900}})
    const errors = []
    page.on('console', m => {if (m.type()==='error') console.error(m.text().slice(0,300))})
    page.on('pageerror', e => errors.push(e.message))
    page.on('response', r => {if (r.status() >= 400) errors.push(r.url())})
    await page.goto('http://127.0.0.1:'+(process.env.PORT || 4717))
    const select = async name => {
      await page.selectOption('#sample',name)
      await page.waitForFunction(n => document.querySelector('#name').textContent === n ||
        document.querySelector('#status').textContent.includes('失败'), name)
      assert.equal(await page.textContent('#name'),name,await page.textContent('#status'))
    }
    if (!process.env.ONLY_CALC) {
      await page.waitForFunction(()=>document.querySelector('#name').textContent === 'review.docx')
      assert.match(await page.textContent('#status'),/已渲染/)
      await page.screenshot({path:dir+'/word.png'})
      await select('report.pdf')
      assert.equal(await page.textContent('#pages'),'1 / 2')
      await page.screenshot({path:dir+'/pdf.png'})
      const width = await page.locator('article canvas').evaluate(c=>c.width)
      await page.click('#next')
      await page.waitForFunction(()=>document.querySelector('#pages').textContent==='2 / 2')
      await page.selectOption('#scale',{label:'125%'})
      await page.waitForFunction(w=>document.querySelector('article canvas').width>w,width)
      await page.selectOption('#scale',{label:'100%'})
      await page.waitForFunction(w=>document.querySelector('article canvas').width===w,width)
      await select('chapters.docx')
      await page.click('#next')
      await page.waitForFunction(()=>document.querySelector('#pages').textContent==='2 / 2')
    }
    for (const name of ['overview.xlsx','types.xlsx','matrix.xlsx']) {
      await select(name)
      const grid = page.frameLocator('main iframe').locator('opencalc-sheet')
      const state = await grid.evaluate(async el => {
        const wasm = (await el.ready).wasmApi()
        return [el.access,wasm.session_read_only(),JSON.parse(wasm.session_sheet_names())[0]]
      })
      assert.deepEqual(state,['view',true,{'overview.xlsx':'Orders','types.xlsx':'Dates & values','matrix.xlsx':'Data'}[name]])
      if (name === 'overview.xlsx') {
        await page.frameLocator('main iframe').getByText('Summary',{exact:true}).first().waitFor()
        await page.screenshot({path:dir+'/excel.png'})
        await page.frameLocator('main iframe').getByText('Summary',{exact:true}).first().click()
      }
    }
    if (!process.env.ONLY_CALC) await select('review.docx')
    assert.deepEqual(errors,[])
    console.log('Browser smoke passed')
  } finally {
    await browser.close()
  }
}
smoke().catch(e=>{console.error(e);process.exitCode=1})
