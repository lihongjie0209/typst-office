import {openDocument, packageFontProvider} from './assets/doc/src/index.js'

const fontProvider = packageFontProvider(new URL('./assets/doc/pkg/fonts/', import.meta.url))
let active, committed, font, math, pending
async function load(bytes) {
  font ??= await (await fetch('./assets/cjk.ttf')).arrayBuffer()
  const doc = await openDocument(bytes, {fontProvider})
  try {
    doc.registerFallbackFont(font, ['Hani'])
    if (doc.missingCodePoints().length) {
      math ??= await (await fetch('./assets/math.ttf')).arrayBuffer()
      doc.registerFallbackFont(math, ['Latn'])
    }
    return doc
  } catch (error) {
    doc.free()
    throw error
  }
}

// The Rust paginator moves pages out of the previous layout. Do not let a
// queued navigation read an uncommitted revision. A discarded in-place edit
// is recovered lazily from the last accepted bytes.
async function render({id, bytes, page, scale, width, ratio, locate, previousKey, continuous}) {
  let doc = active, stats
  try {
    if (bytes) {
      stats = doc?.refresh?.(bytes)
      if (!stats || doc.missingCodePoints().length) {
        doc = await load(bytes)
        stats = null
      }
    } else if (!doc) {
      active = doc = await load(committed)
    }
    const count = doc.pageCount
    page = Math.max(0, Math.min(count - 1, page))
    const {widthPt, heightPt} = doc.pageSize(page)
    const zoom = scale || Math.min(2, (width - 44) * 72 / (96 * widthPt))
    const dpi = Math.min(96 * Math.max(0.1, zoom) * ratio, 72 * Math.sqrt(14000000 / (widthPt * heightPt)))
    const key = [page,dpi,ratio,doc.pagePaintKey(page)].join('/')
    const skipped = key === previousKey
    const bitmap = skipped ? null : doc.renderPage(page, {dpi})
    const missing = doc.missingCodePoints().length
    const boxes = locate ? Array.from({length:Math.min(count,512)}, (_,i) => doc.textBoxes(i)) : null
    const sizes = continuous ? doc.pageSizes() : null
    const decision = bytes && new Promise(resolve => { pending = {id,resolve} })
    postMessage({id, page, count, key, skipped, missing, boxes, sizes, stats,
      w:bitmap?.width, h:bitmap?.height, rgba:bitmap?.rgba}, bitmap ? [bitmap.rgba.buffer] : [])
    if (decision) {
      if (await decision) {
        if (doc !== active) active?.free()
        active = doc
        committed = bytes
      } else {
        if (doc !== active) active?.free()
        doc.free()
        active = null
      }
      pending = null
    }
  } catch (err) {
    if (doc && doc !== active) doc.free()
    if (bytes) { active?.free(); active = null }
    postMessage({id, error:String(err)})
  }
}

let queue = Promise.resolve()
onmessage = ({data}) => {
  if ('accept' in data) {
    if (data.id === pending?.id) pending.resolve(data.accept)
  } else {
    queue = queue.then(() => render(data))
  }
}
