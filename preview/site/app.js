const el = q => document.querySelector(q)
const sample = el('#sample'), file = el('#file'), status = el('#status')
const scale = el('#scale'), stage = el('main'), sheet = el('section'), doc = el('article')
const canvas = el('canvas')
let revision = 0, page = 0, current = '', worker, grid, tag, live
const fail = error => status.textContent = '预览失败 · ' + String(error).slice(0,180)
let pdf, pendingPdf
function releasePdf() {
  pdf?.destroy()
  pdf = undefined
}
function show(name, isDoc) {
  if (!isPdf(name)) releasePdf()
  doc.hidden = el('#tools').hidden = !isDoc
  sheet.hidden = isDoc
  if (current !== name) stage.scrollTop = stage.scrollLeft = 0
  el('#name').textContent = current = name
}
const isPdf = name => /\.pdf$/i.test(name)
function pager(name, next, count) {
  show(name,true)
  if (page !== next) stage.scrollTop = 0
  page = next
  el('#pages').textContent = (page+1) + ' / ' + count
  el('#prev').disabled = page === 0
  el('#next').disabled = page === count - 1
}
async function drawPdf(id, name, bytes, target) {
  const valid = () => id === revision
  let task
  try {
    const {openPdf,renderPdf} = await import('./pdf.js')
    if (!valid()) return
    task = bytes ? openPdf(bytes) : pdf
    if (bytes) pendingPdf = task
    const ratio = Math.min(devicePixelRatio,2)
    const frame = await renderPdf(task,target,stage.clientWidth,parseInt(scale.value)/100,ratio,valid)
    if (!valid()) return
    if (bytes) {
      releasePdf()
      pdf = task
    }
    pager(name,frame.page,frame.count)
    canvas.width = frame.canvas.width
    canvas.height = frame.canvas.height
    canvas.style.width = canvas.width / ratio + 'px'
    canvas.getContext('2d').drawImage(frame.canvas,0,0)
    status.textContent = 'PDF.js · 已渲染'
  } catch (error) {
    if (valid()) fail(error)
  } finally {
    if (task && task === pendingPdf) {
      pendingPdf = undefined
      if (task !== pdf) await task.destroy()
    }
  }
}
function draw(id, name, bytes, target) {
  if (isPdf(name)) return drawPdf(id,name,bytes,target)
  if (!worker) {
    worker = new Worker('./doc.js', {type:'module'})
    worker.onerror = e => { fail(e.message); worker.terminate(); worker = undefined }
  }
  worker.onmessage = ({data}) => {
    if (data.id !== revision || data.id !== id) return
    if (data.error) return fail(data.error)
    pager(name,data.page,data.count)
    canvas.width = data.w
    canvas.height = data.h
    canvas.style.width = data.w / pixelRatio + 'px'
    canvas.getContext('2d').putImageData(new ImageData(data.rgba,data.w,data.h),0,0)
    status.textContent = data.missing ? '有 ' + data.missing + ' 个字符缺少字形' : 'OpenDoc · 已渲染'
  }
  const pixelRatio = Math.min(devicePixelRatio,2)
  worker.postMessage({id,bytes,page:target,scale:parseInt(scale.value)/100,
    ratio:pixelRatio,width:stage.clientWidth},bytes?[bytes]:[])
}
function redraw(target) {
  if (!doc.hidden && (worker || pdf)) draw(++revision,current,null,target)
}
el('#prev').onclick = () => redraw(page-1)
el('#next').onclick = () => redraw(page+1)
scale.onchange = () => redraw(page)
let timer
onresize = () => { clearTimeout(timer); if (scale.value === '0') timer = setTimeout(()=>redraw(page),200) }

let opening = Promise.resolve()
async function load(name, getBytes) {
  const id = ++revision
  pendingPdf?.destroy()
  pendingPdf = undefined
  status.textContent = '加载中…'
  try {
    const bytes = await getBytes()
    if (revision !== id) return
    if (isPdf(name) || /\.docx$/i.test(name)) return draw(id,name,bytes,name === current ? page : 0)
    if (!/\.xlsx$/i.test(name)) throw Error('请选择 PDF、DOCX 或 XLSX')
    // Serialize workbook replacement. Never let a slower open finish after a newer one.
    opening = opening.catch(()=>{}).then(async () => {
      await import('./assets/calc/embed.js')
      if (revision !== id) return
      if (!grid) {
        grid = document.createElement('opencalc-sheet')
        sheet.append(grid)
        await grid.ready
        grid.chrome({menubar:false,toolbar:false,formulabar:false})
      }
      await grid.configure({access:'view'})
      if (revision !== id) return
      if (!await grid.open(bytes,name)) throw Error("无法读取工作簿")
      await grid.configure({access:'view'})
      if (revision !== id) return
      show(name,false)
      window.dispatchEvent(new Event('resize'))
      status.textContent = 'OpenCalc · 只读工作表'
    })
    await opening
  } catch (error) { if (id === revision) fail(error) }
}
async function fetchBytes(path) {
  const res = await fetch(path)
  if (!res.ok) throw Error('文件不可用')
  return res.arrayBuffer()
}
async function poll() {
  if (sample.value !== 'live') return
  try {
    const res = await fetch('/output',{method:'HEAD',cache:'no-store'})
    if (sample.value !== 'live') return
    if (!res.ok) { status.textContent='等待编译输出…'; return }
    const next = res.headers.get('etag')
    if (next !== tag) { tag = next; await load(live,()=>fetchBytes('/output')) }
  } catch { status.textContent='等待本地服务…' }
}
sample.onchange = () => {
  tag = undefined
  const name = sample.value
  if (name === 'live') return poll()
  load(name,()=>fetchBytes('./samples/'+name))
}
el('#choose').onclick = () => file.click()
file.onchange = () => {
  const input = file.files[0]
  if (!input) return
  sample.value = ''
  load(input.name,()=>input.arrayBuffer())
  file.value = ''
}
live = await fetch('/config').then(r=>r.json()).then(c=>c.name).catch(()=>null)
if (live) {
  sample.add(new Option('跟随编译输出','live'),0)
  sample.value = 'live'
  setInterval(poll,isPdf(live) ? 250 : 600)
}
sample.onchange()
