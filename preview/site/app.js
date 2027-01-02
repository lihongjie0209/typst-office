import {createPreview} from './index.js'
import {attachSource} from './source.js'

const $=id=>document.getElementById(id)
const stage=document.querySelector('main')
const view=createPreview(stage)
const source=attachSource(view,stage)
let live=true, version='', busy=false

stage.addEventListener('typst-render',({detail:s})=>{
  $('name').textContent=s.name
  $('tools').hidden=!s.pageCount
  $('continuous').setAttribute('aria-pressed',String(s.continuous))
  $('prev').disabled=s.page<=1
  $('next').disabled=s.page>=s.pageCount
  $('pages').textContent=s.page+' / '+s.pageCount
  $('scale').value=s.zoom ? Math.round(s.zoom*100)+'%' : '0'
  const label={pdf:'PDF.js',docx:'OpenDoc',xlsx:'OpenCalc'}[s.format]
  const info=s.updatedCells!=null ? '更新 '+s.updatedCells+' 格' : s.skipped ? '复用当前页' :
    s.continuous ? '连续滚动' : s.pageCount ? '更新 '+s.updatedTiles+' / '+s.totalTiles+' 图块' : '工作簿'
  $('status').textContent=label+' · 已渲染 · '+info+(s.reusedPages ? ' · 复用 '+s.reusedPages+' 页排版' : '')+(s.missing ? ' · 缺少 '+s.missing+' 个字形' : '')
})
function failed(err){$('status').textContent='预览失败 · '+err.message}
stage.addEventListener('typst-error',event=>failed(event.detail))
$('continuous').onclick=()=>view.setContinuous(!view.state.continuous).catch(failed)
$('prev').onclick=()=>view.goToPage(view.state.page-1).catch(failed)
$('next').onclick=()=>view.goToPage(view.state.page+1).catch(failed)
$('scale').onchange=()=>view.setZoom(parseFloat($('scale').value)/100).catch(failed)
new ResizeObserver(()=>{
  if (view.state?.zoom===0 && view.state.pageCount) view.setZoom(0).catch(failed)
}).observe(stage)

let selection=0
async function choose(name,file) {
  const id=++selection
  live=false
  $('status').textContent='正在预览…'
  try {
    const bytes=file || await (await fetch('./samples/'+name)).arrayBuffer()
    if (id===selection && await view.open(name,bytes)) source.update([])
  } catch(err){if (id===selection) failed(err)}
}
$('sample').onchange=()=>choose($('sample').value)
$('choose').onclick=()=>$('file').click()
$('file').onchange=()=>{
  const file=$('file').files[0]
  if (file){$('sample').value=''; choose(file.name,file)}
  $('file').value=''
}

async function poll(name) {
  if (!live || busy) return
  busy=true
  try {
    const response=await fetch('/revision?from='+encodeURIComponent(version))
    if (!live || response.status===204) return
    if (!response.ok) throw Error('读取版本失败')
    const revision=await response.json()
    if (!live) return
    const {changes,map}=revision
    if (!changes || !await view.patch(changes,map)) {
      const output=await fetch('/output')
      if (output.headers.get('etag')!=='"'+revision.version+'"') return
      const bytes=await output.arrayBuffer()
      if (!live) return
      const result=version ? await view.refresh(bytes,map) : await view.open(name,bytes,map)
      if (!result || !live) return
    }
    source.update(map?.files||[])
    version=revision.version
  } catch(err){if (live) failed(err)}
  finally {busy=false; if (live) setTimeout(()=>poll(name),250)}
}
const {name}=await (await fetch('/config')).json()
if (name) {
  $('sample').value=''
  $('status').textContent='正在等待编译…'
  poll(name)
} else if (live) choose($('sample').value)
