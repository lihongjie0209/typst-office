import {virtualize} from './virtual.js'
import {openNative,renderNative} from './native.js'
import {findAnchor,hitAnchor} from './anchors.js'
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
    decide(id,accept) { worker.postMessage({id,accept}) },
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
  let state=null, engine, article, canvas, mark, scroll
  const rasters=new WeakMap()
  let generation=0, destroyed=false, anchors=[], map=null
  const reveal = point => {
    if (point) stage.dispatchEvent(new CustomEvent('typst-source',{detail:point}))
  }
  function pick(event) {
    const r=event.currentTarget.getBoundingClientRect()
    const page=Number(event.currentTarget.dataset.page)
    const x=(event.clientX-r.left)/r.width, y=(event.clientY-r.top)/r.height
    reveal(hitAnchor(anchors,page,x,y))
  }
  function highlight(p,target) {
    mark?.remove()
    mark=document.createElement('div')
    mark.style.cssText='position:absolute;pointer-events:none;background:#1cbfa638;outline:1px solid #0a907c'
    const {offsetLeft:x,offsetTop:y,offsetWidth:w,offsetHeight:h}=target
    Object.assign(mark.style,{left:x+p.x*w+'px',top:y+p.y*h+'px',width:p.w*w+'px',height:p.h*h+'px'})
    target.parentElement.append(mark)
    mark.scrollIntoView({block:'nearest',inline:'nearest'})
  }
  function commit(next) {
    state=Object.freeze(next)
    stage.dispatchEvent(new CustomEvent('typst-render',{detail:state}))
    return state
  }
  function draw(target,result,ratio,continuous) {
    const old=rasters.get(target)
    let totalTiles=old?.totalTiles, updatedTiles=0, pixels=old?.pixels
    if (!result.skipped) {
      target.style.height=''
      let previous=old?.pixels
      if (!previous && old && continuous) {
        const data=target.getContext('2d').getImageData(0,0,target.width,target.height).data
        previous=new Uint32Array(data.buffer)
      }
      const diff=paint(target,result,previous,ratio)
      totalTiles=diff.totalTiles
      updatedTiles=diff.updatedTiles
      // Only retain the current single-page pixel buffer. Virtual pages
      // already own their canvas and must be collectible upon eviction.
      if (!continuous) pixels=diff.pixels
    }
    target.dataset.page=result.page+1
    target.onclick=pick
    rasters.set(target,{ratio,key:result.key,totalTiles,pixels})
    return {totalTiles,updatedTiles}
  }
  function mountScroll(task,initial,{page,count,sizes},format,width,zoom,ratio,offset) {
    const estimate={width:initial.width/ratio,height:initial.height/ratio}
    return virtualize(stage,{
      page:page+1,count,initialCanvas:initial,offset,
      getSize(page) {
        const size=sizes?.[page-1]
        if (!size) return estimate
        const {widthPt:w,heightPt:h}=size
        const scale=zoom || (format==='pdf' ? (width-44)*72/(96*w) : Math.min(2,(width-44)*72/(96*w)))
        const factor=Math.min(96*Math.max(0.1,scale)*ratio/72,Math.sqrt(14000000/(w*h)))
        return {width:Math.ceil(w*factor)/ratio,height:Math.ceil(h*factor)/ratio}
      },
      async render(page,signal) {
        const frame=format==='pdf'
          ? task.native
            ? await renderNative(task,page-1,width,zoom,ratio,()=>!signal.aborted,signal)
            : await (await import('./pdf.js')).renderPdf(task,page-1,width,zoom,ratio,()=>!signal.aborted)
          : await task.render({page:page-1,width,scale:zoom,ratio})
        if (!frame || signal.aborted) return null
        const target=document.createElement('canvas')
        draw(target,frame,ratio,true)
        return target
      },
      onPage(page) {
        mark?.remove()
        commit({...state,page,skipped:false,updatedTiles:0,totalTiles:0})
      },
      onError(error) { stage.dispatchEvent(new CustomEvent('typst-error',{detail:error})) }
    })
  }
  async function display(name,data,newMap,refresh,page,zoom,continuous=false) {
    if (destroyed) throw Error('Preview destroyed')
    const format=name.split('.').pop().toLowerCase()
    if (!['xlsx','pdf','docx'].includes(format)) throw Error('Unsupported format')
    const id=++generation, current=()=>id===generation
    let next, decision, accepted=false
    try {
      const bytes=data instanceof Blob ? new Uint8Array(await data.arrayBuffer())
        : data==null ? null : new Uint8Array(data).slice()
      if (!current()) return null
      if (bytes && format==='docx' && (bytes[0]!==80 || bytes[1]!==75 || bytes[2]!==3 || bytes[3]!==4)) throw Error('Expected DOCX package')
      if (!bytes && (!engine || format==='xlsx')) throw Error('Expected paged document')
      const ratio=window.devicePixelRatio||1, width=stage.clientWidth
      const locations=newMap?.locations||[]
      const retained=scroll ? scroll.canvas(page) : canvas
      const previous=retained && rasters.get(retained)
      let result
      if (format==='xlsx') {
        next=sheetEngine(stage)
        await next.open(bytes,name)
      } else if (format==='pdf') {
        const native=!!newMap?.native
        const pdf=native ? null : await import('./pdf.js')
        if (!current()) return null
        if (bytes) next=native ? openNative(newMap) : pdf.openPdf(bytes)
        const task=next||engine
        const count=(await task.promise).numPages
        if (!current()) return null
        const reuse=refresh && page<=count && ratio===previous?.ratio && map?.pages?.[page-1] &&
          map.pages[page-1]===newMap?.pages?.[page-1] && zoom===state.zoom && page===state.page
        result=reuse ? {page:page-1,count,skipped:true,sizes:task.sizes}
          : await (native ? renderNative : pdf.renderPdf)(task,page-1,width,zoom,ratio,current)
      } else {
        if (bytes && !refresh) next=wordEngine()
        const task=next||engine
        result=await task.render({bytes,page:page-1,scale:zoom,width,ratio,continuous,
          locate:!!bytes && !!locations.length,previousKey:refresh ? previous?.key : null})
        if (bytes && result) decision=ok=>task.decide(result.id,ok)
      }
      if (!current()) return null
      const points=result?.boxes ? alignWord(locations,result.boxes) : locations
      const offset=continuous && scroll && refresh ? scroll.offset() : 0
      mark?.remove()
      scroll?.destroy()
      scroll=null
      let diff={updatedTiles:0,totalTiles:0}
      if (format==='xlsx') {
        next.frame.contentWindow.onCell=cell=>reveal(anchors.find(p=>
          p.sheet===cell.sheet && p.row===cell.row && p.col===cell.col))
        article?.remove()
        article=canvas=null
      } else {
        const target=retained||document.createElement('canvas')
        diff=draw(target,result,ratio,continuous)
        if (continuous) {
          article?.remove()
          article=canvas=null
          scroll=mountScroll(next||engine,target,result,format,width,zoom,ratio,offset)
        } else if (!article) {
          article=document.createElement('article')
          article.style.position='relative'
          canvas=target
          article.append(canvas)
          stage.append(article)
          stage.scrollTop=0
        }
      }
      if (next) {
        engine?.destroy()
        engine=next
        next=null
      }
      if (bytes) {
        map=newMap
        anchors=points
      }
      accepted=true
      return commit({name,format,zoom,page:result?result.page+1:0,pageCount:result?.count||0,
        ...diff,continuous,native:!!engine.native,skipped:!!result?.skipped,updatedCells:null,layoutChanges:0,missing:result?.missing||0,
        reusedPages:result?.stats?.reusedPages||0})
    } catch (err) {
      if (current()) throw err
      return null
    } finally {
      decision?.(accepted)
      next?.destroy()
    }
  }
  const view={
    get state(){return state},
    open:(name,data,map)=>display(name,data,map,false,1,1),
    async refresh(data,map) {
      if (!state) throw Error('No document')
      return display(state.name,data,map,true,state.page,state.zoom,state.continuous)
    },
    async patch(changes,newMap) {
      if (state?.format!=='xlsx') return false
      const id=++generation
      if (!await engine.frame.contentWindow.viewer.patch(changes) || id!==generation) return false
      map=newMap
      anchors=map?.locations||[]
      commit({...state,updatedCells:changes[0]?.layout ? null : changes.length,layoutChanges:changes[0]?.layout ? changes.length : 0})
      return true
    },
    async goToPage(page) {
      if (!state || !Number.isInteger(page)) throw Error('Invalid page')
      if (scroll) return await scroll.jump(page) ? state : null
      return display(state.name,null,map,false,page,state.zoom)
    },
    async setZoom(zoom) {
      if (!state || !Number.isFinite(zoom) || zoom<0) throw Error('Invalid zoom')
      return display(state.name,null,map,false,state.page,zoom,state.continuous)
    },
    async setContinuous(enabled) {
      if (!state?.pageCount) throw Error('Expected paged document')
      if (!!enabled===state.continuous) return state
      return display(state.name,null,map,false,state.page,state.zoom,!!enabled)
    },
    async jumpToSource(source) {
      const before=anchors
      const point=findAnchor(anchors,source,state?.page)
      if (!point) return false
      if (point.sheet) return engine.frame.contentWindow.viewer.jump(point.sheet,point.row,point.col)
      if (point.page!==state.page && !await view.goToPage(point.page)) return false
      const target=scroll ? scroll.canvas(point.page)||await scroll.jump(point.page) : canvas
      if (!target || before!==anchors) return false
      highlight(point,target)
      return true
    },
    destroy() {
      generation++
      destroyed=true
      scroll?.destroy()
      engine?.destroy()
      article?.remove()
      scroll=engine=state=article=canvas=mark=map=null
      anchors=[]
    }
  }
  return view
}
