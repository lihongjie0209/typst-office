import {paint} from './tiles.js'

function wordEngine() {
  const worker = new Worker(new URL('./doc.js',import.meta.url), {type:'module'})
  const pending = new Map()
  let id = 0
  worker.onmessage = ({data}) => {
    const request = pending.get(data.id)
    pending.delete(data.id)
    if (data.error) request.reject(Error(data.error))
    else request.resolve(data)
  }
  worker.onerror = event => {
    for (const p of pending.values()) p.reject(Error(event.message))
    pending.clear()
  }
  return {
    render(args) {
      return new Promise((resolve,reject)=>{
        pending.set(++id,{resolve,reject})
        worker.postMessage({id,...args})
      })
    },
    destroy() {
      worker.terminate()
      for (const p of pending.values()) p.resolve(null)
      pending.clear()
    }
  }
}

// Align by reading order. Word's physical lines may split a Typst text run.
function alignWord(locations, boxes) {
  const norm = s => s.normalize('NFKC').replace(/\s/g,'')
  const lines = []
  let text = ''
  for (const [i, list] of boxes.entries()) {
    for (const box of list) {
      const part = norm(box.text)
      if (!part) continue
      lines.push({...box,page:i+1,start:text.length,end:text.length+part.length})
      text += part
    }
  }
  let offset=0, index=0
  const matches = []
  for (const source of locations) {
    const part = norm(source.text)
    if (!part) continue
    const start = text.indexOf(part,offset)
    if (start<0) continue
    offset = start+part.length
    while (lines[index]?.end<=start) index++
    for (let i=index;lines[i]?.start<offset;i++) {
      matches.push({...lines[i],...source,approximate:true})
    }
  }
  return matches
}

function sheetEngine(stage) {
  const frame = document.createElement('iframe')
  frame.title = 'Excel'
  frame.style.cssText='border:0;width:100%;height:100%;display:block;visibility:hidden;position:absolute'
  const ready = new Promise(resolve=>{ frame.onload=resolve })
  frame.src = new URL('./sheet.html',import.meta.url)
  stage.append(frame)
  return {
    frame,
    async open(bytes,name) {
      await ready
      if (!await frame.contentWindow.viewer.open(bytes,name)) throw Error('Cannot open workbook')
      frame.style.visibility=''
      frame.style.position=''
    },
    destroy(){frame.remove()}
  }
}

export function createPreview(stage) {
  let state=null, engine, article, canvas, pixels, mark, paintKey, lastRatio
  let generation=0, destroyed=false, anchors=[], map=null
  const reveal = point => {
    if (point) stage.dispatchEvent(new CustomEvent('typst-source',{detail:point}))
  }
  function pick(event) {
    const r=canvas.getBoundingClientRect()
    const x=(event.clientX-r.left)/r.width, y=(event.clientY-r.top)/r.height
    reveal(anchors.find(p=>p.page===state.page && p.x<=x && x<=p.x+p.w && p.y<=y && y<=p.y+p.h))
  }
  function highlight(p) {
    mark?.remove()
    mark=document.createElement('div')
    mark.style.cssText='position:absolute;pointer-events:none;background:#1cbfa638;outline:1px solid #0a907c'
    const {offsetLeft:x,offsetTop:y,offsetWidth:w,offsetHeight:h}=canvas
    Object.assign(mark.style,{left:x+p.x*w+'px',top:y+p.y*h+'px',width:p.w*w+'px',height:p.h*h+'px'})
    article.append(mark)
    mark.scrollIntoView({block:'nearest',inline:'nearest'})
  }
  function commit(next) {
    state=Object.freeze(next)
    stage.dispatchEvent(new CustomEvent('typst-render',{detail:state}))
    return state
  }
  async function display(name,data,newMap,refresh,page,zoom) {
    if (destroyed) throw Error('Preview destroyed')
    const format=name.split('.').pop().toLowerCase()
    if (!['xlsx','pdf','docx'].includes(format)) throw Error('Unsupported format')
    const id=++generation, current=()=>id===generation
    let next
    try {
      const bytes=data instanceof Blob ? new Uint8Array(await data.arrayBuffer())
        : data==null ? null : new Uint8Array(data).slice()
      if (!current()) return null
      if (bytes && format==='docx' && (bytes[0]!==80 || bytes[1]!==75 || bytes[2]!==3 || bytes[3]!==4)) throw Error('Expected DOCX package')
      if (!bytes && (!engine || format==='xlsx')) throw Error('Expected paged document')
      let result, skipped=false
      const ratio=window.devicePixelRatio||1, width=stage.clientWidth
      const locations=newMap?.locations||[]
      if (format==='xlsx') {
        next=sheetEngine(stage)
        await next.open(bytes,name)
      } else if (format==='pdf') {
        const pdf=await import('./pdf.js')
        if (!current()) return null
        if (bytes) next=pdf.openPdf(bytes)
        const task=next||engine
        const count=(await task.promise).numPages
        if (!current()) return null
        skipped=!!(bytes && refresh && page<=count && ratio===lastRatio && map?.pages?.[page-1] &&
          map.pages[page-1]===newMap?.pages?.[page-1] && zoom===state.zoom && page===state.page)
        result=skipped ? {page:page-1,count} : await pdf.renderPdf(task,page-1,width,zoom,ratio,current)
      } else {
        if (bytes) next=wordEngine()
        result=await (next||engine).render({bytes,page:page-1,scale:zoom,width,ratio,locate:!!bytes && !!locations.length,
          previousKey:refresh ? paintKey : null})
        skipped=result?.skipped
      }
      if (!current()) return null
      let updatedTiles=0,totalTiles=0
      if (format==='xlsx') {
        next.frame.contentWindow.onCell=cell=>reveal(anchors.find(p=>
          p.sheet===cell.sheet && p.row===cell.row && p.col===cell.col))
        article?.remove()
        article=canvas=pixels=null
      } else {
        if (!article) {
          article=document.createElement('article')
          article.style.position='relative'
          canvas=document.createElement('canvas')
          canvas.onclick=pick
          article.append(canvas)
          stage.append(article)
        }
        mark?.remove()
        if (skipped) totalTiles=state.totalTiles
        else {
          const diff=paint(canvas,result,pixels,ratio)
          pixels=diff.pixels
          updatedTiles=diff.updatedTiles
          totalTiles=diff.totalTiles
        }
      }
      paintKey=result?.key
      lastRatio=ratio
      if (next) {
        engine?.destroy()
        engine=next
        next=null
        map=newMap
        anchors=result?.boxes ? alignWord(locations,result.boxes) : locations
      }
      return commit({name,format,zoom,page:result?result.page+1:0,pageCount:result?.count||0,
        updatedTiles,totalTiles,skipped,updatedCells:null,missing:result?.missing||0})
    } catch (err) {
      if (current()) throw err
      return null
    } finally {
      next?.destroy()
    }
  }
  const view={
    get state(){return state},
    open:(name,data,map)=>display(name,data,map,false,1,1),
    async refresh(data,map) {
      if (!state) throw Error('No document')
      return display(state.name,data,map,true,state.page,state.zoom)
    },
    async patch(changes,newMap) {
      if (state?.format!=='xlsx') return false
      const id=++generation
      if (!await engine.frame.contentWindow.viewer.patch(changes) || id!==generation) return false
      map=newMap
      anchors=map?.locations||[]
      commit({...state,updatedCells:changes.length})
      return true
    },
    async goToPage(page) {
      if (!state || !Number.isInteger(page)) throw Error('Invalid page')
      return display(state.name,null,map,false,page,state.zoom)
    },
    async setZoom(zoom) {
      if (!state || !Number.isFinite(zoom) || zoom<0) throw Error('Invalid zoom')
      return display(state.name,null,map,false,state.page,zoom)
    },
    async jumpToSource({file,line,column=1}) {
      const point=anchors.filter(p=>p.file===file && p.line===line)
        .sort((a,b)=>Math.abs(a.column-column)-Math.abs(b.column-column))[0]
      if (!point) return false
      if (point.sheet) return engine.frame.contentWindow.viewer.jump(point.sheet,point.row,point.col)
      if (point.page!==state.page && !await view.goToPage(point.page)) return false
      highlight(point)
      return true
    },
    destroy() {
      generation++
      destroyed=true
      engine?.destroy()
      article?.remove()
      engine=state=article=canvas=pixels=mark=map=null
      anchors=[]
    }
  }
  return view
}
