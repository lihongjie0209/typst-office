import {openDocument, packageFontProvider} from './assets/doc/src/index.js'

let active, font, math
const fontProvider = packageFontProvider(new URL('./assets/doc/pkg/fonts/', import.meta.url))
async function render({data:{id, bytes, page, scale, width, ratio, locate}}) {
  let doc = active
  try {
    if (bytes) {
      font ??= await (await fetch('./assets/cjk.ttf')).arrayBuffer()
      doc = await openDocument(bytes, {fontProvider})
      doc.registerFallbackFont(font, ['Hani'])
      if (doc.missingCodePoints().length) {
        math ??= await (await fetch("./assets/math.ttf")).arrayBuffer()
        doc.registerFallbackFont(math, ["Latn"])
      }
    }
    const count = doc.pageCount
    page = Math.max(0, Math.min(count - 1, page))
    const {widthPt, heightPt} = doc.pageSize(page)
    const zoom = scale || Math.min(2, (width - 44) * 72 / (96 * widthPt))
    const dpi = Math.min(96 * Math.max(0.1, zoom) * ratio, 72 * Math.sqrt(14000000 / (widthPt * heightPt)))
    const {width:w, height:h, rgba} = doc.renderPage(page, {dpi})
    const missing = doc.missingCodePoints().length
    if (bytes) { active?.free(); active = doc }
    const boxes = locate ? Array.from({length:Math.min(count, 512)}, (_,i) => doc.textBoxes(i)) : null
    postMessage({id, page, count, w, h, rgba, missing, boxes}, [rgba.buffer])
  } catch (err) {
    if (doc && doc !== active) doc.free()
    postMessage({id, error:String(err)})
  }
}
let queue = Promise.resolve()
onmessage = event => { queue = queue.then(() => render(event)) }
