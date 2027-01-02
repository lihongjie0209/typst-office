// Load PDF.js and its assets only when a PDF is opened. No external services.
import { getDocument, GlobalWorkerOptions } from './assets/pdf/build/pdf.min.mjs'

const asset = path => new URL('./assets/pdf/' + path, import.meta.url).href
GlobalWorkerOptions.workerSrc = asset('build/pdf.worker.min.mjs')

export function openPdf(bytes) {
  return getDocument({
    data:bytes,
    cMapUrl:asset('cmaps/'), cMapPacked:true,
    standardFontDataUrl:asset('standard_fonts/'),
    wasmUrl:asset('wasm/'), iccUrl:asset('iccs/'),
    enableXfa:false,
  })
}

// Render off screen so a failed or superseded refresh never blanks the last page.
export async function renderPdf(task, target, width, scale, ratio, valid) {
  const pdf = await task.promise
  const count = pdf.numPages
  const page = Math.max(0, Math.min(count - 1, target))
  if (!valid()) return
  const source = await pdf.getPage(page + 1)
  if (!valid()) return
  const base = source.getViewport({scale:1})
  const zoom = scale ? scale * 96 / 72 : Math.max(1, width - 44) / base.width
  const factor = Math.min(zoom * ratio, 8192 / Math.max(base.width,base.height),
    Math.sqrt(14000000 / (base.width * base.height)))
  const viewport = source.getViewport({scale:factor})
  const canvas = document.createElement('canvas')
  canvas.width = Math.ceil(viewport.width)
  canvas.height = Math.ceil(viewport.height)
  try {
    await source.render({canvas,viewport}).promise
    return {canvas,page,count}
  } finally {
    source.cleanup()
  }
}
