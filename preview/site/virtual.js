// Only the page geometry is kept for the whole document. Page numbers start at 1.
export function virtualize(stage, {count, page=1, offset=0, getSize, render, onPage, onError, initialCanvas}) {
  if (!Number.isSafeInteger(count) || count<1 || !Number.isInteger(page) || page<1 || page>count) {
    throw RangeError('Invalid page range')
  }
  const gap=22, limit=9, concurrency=2
  const widths=new Float64Array(count+1)
  const heights=new Float64Array(count+1)
  const tops=new Float64Array(count+2)
  const slots=new Map()
  const article=document.createElement('article')
  article.style.cssText='position:relative;padding:0;min-width:100%;overflow-anchor:none;overflow:clip'
  for (let i=1;i<=count;i++) {
    const {width,height}=getSize(i)
    widths[i]=width
    heights[i]=height
  }
  const overflow=stage.style.overflow
  stage.style.overflow='auto'
  stage.append(article)
  let active=page, frame=0, pending=0, destroyed=false
  let scrollHeight, pinnedTop, correction=0

  function layout() {
    let widest=0
    tops[1]=gap
    for (let i=1;i<=count;i++) {
      widest=Math.max(widest,widths[i])
      tops[i+1]=tops[i]+heights[i]+gap
    }
    // Browsers cap element height. Compress just the scrollbar for very long books.
    scrollHeight=Math.min(Math.ceil(tops[count+1]),12000000)
    article.style.height=scrollHeight+'px'
    article.style.width=widest+2*gap+'px'
  }
  function factor() {
    return Math.max(1,(tops[count+1]-stage.clientHeight)/Math.max(1,scrollHeight-stage.clientHeight))
  }
  // Preserve fractional scroll positions through repeated size corrections.
  // Rounding to a physical pixel is amplified on compressed scrollbars.
  function scrollTo(y) {
    const target=Math.max(0,Math.min(y,tops[count+1]-stage.clientHeight))
    stage.scrollTop=target/factor()
    pinnedTop=stage.scrollTop
    correction=target-pinnedTop*factor()
  }
  function logicalTop() {
    return stage.scrollTop*factor()+(stage.scrollTop===pinnedTop ? correction : 0)
  }
  function locate(y) {
    let lo=1, hi=count
    while (lo<hi) {
      const mid=Math.ceil((lo+hi)/2)
      if (tops[mid]<=y) lo=mid
      else hi=mid-1
    }
    return lo
  }
  function position(i, slot, shift) {
    Object.assign(slot.element.style,{
      width:widths[i]+'px',height:heights[i]+'px',top:tops[i]-shift+'px',
    })
  }
  function ensure(i) {
    if (!slots.has(i)) {
      const element=document.createElement('div')
      element.dataset.page=i
      element.style.cssText='position:absolute;left:0;right:0;margin:auto;background:white'
      article.append(element)
      let resolve
      const ready=new Promise(done=>{resolve=done})
      slots.set(i,{element,ready,resolve,controller:new AbortController()})
    }
    return slots.get(i)
  }
  function evict(i,slot) {
    slots.delete(i)
    slot.controller.abort()
    slot.resolve(null)
    slot.element.remove()
  }

  function attach(i,slot,canvas) {
    // PDF pages may have different sizes. Keep the position within the active
    // page stable when a previously estimated page above it finishes loading.
    const px=s=>s.endsWith('px') ? parseFloat(s) : 0
    const width=px(canvas.style.width)||widths[i]
    const height=px(canvas.style.height)||width*canvas.height/canvas.width
    if (width!==widths[i] || height!==heights[i]) {
      const offset=logicalTop()-tops[active]
      widths[i]=width
      heights[i]=height
      layout()
      scrollTo(tops[active]+offset)
    }
    canvas.dataset.page=i
    Object.assign(canvas.style,{display:'block',width:width+'px',height:height+'px'})
    slot.canvas=canvas
    slot.element.append(canvas)
    slot.resolve(canvas)
  }

  async function load(i,slot) {
    pending++
    slot.started=true
    try {
      await Promise.resolve()
      if (slot.controller.signal.aborted) return
      const canvas=await render(i,slot.controller.signal)
      if (!destroyed && stage.scrollTop!==pinnedTop) update()
      if (slots.get(i)!==slot) return
      if (!canvas) throw Error('Page rendering cancelled')
      attach(i,slot,canvas)
    } catch (error) {
      if (slots.get(i)===slot) {
        slot.failed=true
        slot.resolve(null)
        onError?.(error,i)
      }
    } finally {
      pending--
      update()
    }
  }
  function update() {
    if (destroyed) return
    const top=stage.scrollTop, y=logicalTop(), height=stage.clientHeight
    const focus=top===pinnedTop ? active :
      top>0 && top+height>=scrollHeight-1 ? count : locate(y+Math.min(height/3,120))
    if (top!==pinnedTop) correction=0
    pinnedTop=top
    const changed=active!==focus
    active=focus
    const first=Math.min(focus,locate(y+gap)), last=Math.max(focus,locate(y+height))
    const start=Math.max(1,first-1,focus-limit+2)
    const end=Math.min(count,last+1,start+limit-1)
    for (const [i,slot] of slots) {
      if (i<start || i>end) evict(i,slot)
    }
    const queue=[]
    for (let i=start;i<=end;i++) {
      const slot=ensure(i)
      position(i,slot,y-top)
      if (!slot.canvas && !slot.started) queue.push(i)
    }
    // Load the focused page first, then visible pages, then adjacent pages.
    const rank=i=>i===focus ? -1 : i<first || i>last ? limit : Math.abs(i-focus)
    queue.sort((a,b)=>rank(a)-rank(b))
    while (pending<concurrency && queue.length) {
      const i=queue.shift()
      load(i,slots.get(i))
    }
    if (changed) onPage?.(active)
  }
  function schedule() {
    if (!frame && !destroyed) frame=requestAnimationFrame(()=>{ frame=0; update() })
  }
  function pageOffset() {
    return logicalTop()-tops[active]+gap
  }
  function jump(i,within=0) {
    if (destroyed || !Number.isInteger(i)) return Promise.resolve(null)
    i=Math.max(1,Math.min(i,count))
    const old=slots.get(i)
    if (old?.failed) evict(i,old)
    const changed=i!==active
    active=i
    scrollTo(tops[i]-gap+Math.max(-120,Math.min(within,heights[i])))
    update()
    const ready=slots.get(i).ready
    if (changed) onPage?.(i)
    return ready
  }
  function destroy() {
    if (destroyed) return
    destroyed=true
    observer.disconnect()
    stage.removeEventListener('scroll',schedule)
    cancelAnimationFrame(frame)
    for (const [i,slot] of slots) evict(i,slot)
    article.remove()
    stage.style.overflow=overflow
  }

  layout()
  if (initialCanvas) attach(page,ensure(page),initialCanvas)
  const observer=new ResizeObserver(schedule)
  observer.observe(stage)
  stage.addEventListener('scroll',schedule,{passive:true})
  jump(page,offset)
  return {jump,destroy,article,offset:pageOffset,canvas:i=>slots.get(i)?.canvas||null}
}
