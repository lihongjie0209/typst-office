// A native task references one immutable server revision. No PDF bytes or
// browser-side PDF parser are needed to render these pages.
export function openNative(map) {
  const {sizes,version}=map
  if (!Array.isArray(sizes) || !sizes.length || version==null) {
    throw Error('Missing native page metadata')
  }
  const controller=new AbortController()
  return {
    native:true, sizes, version, signal:controller.signal,
    promise:Promise.resolve({numPages:sizes.length}),
    destroy() { controller.abort() },
  }
}

export async function renderNative(task,target,width,scale,ratio,valid,signal) {
  const {sizes,version}=task
  const count=sizes.length
  const page=Math.max(0,Math.min(count-1,target))
  const active=()=>!task.signal.aborted && !signal?.aborted && valid()
  if (!active()) return
  const {widthPt:w,heightPt:h}=sizes[page]
  const zoom=scale ? scale*96/72 : Math.max(1,width-44)/Math.max(1,w)
  // Leave room for the Rust renderer to round both dimensions to pixels.
  const factor=Math.min(zoom*ratio,16,8192/Math.max(w,h),Math.sqrt(13980000/(w*h)))
  if (!(factor>0)) throw Error('Invalid native page size')
  const query=new URLSearchParams({version,page:page+1,scale:factor})
  const cancel=signal ? AbortSignal.any([task.signal,signal]) : task.signal
  let image
  try {
    const response=await fetch('/page?'+query,{signal:cancel})
    if (!active()) return
    if (!response.ok) throw Error('Native page request failed ('+response.status+')')
    image=await createImageBitmap(await response.blob())
    if (!active()) return
    const canvas=document.createElement('canvas')
    canvas.width=image.width
    canvas.height=image.height
    canvas.getContext('2d').drawImage(image,0,0)
    return {canvas,page,count,sizes}
  } catch (error) {
    if (active()) throw error
  } finally {
    image?.close()
  }
}
