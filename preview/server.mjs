// Serve only the packaged demo and one explicitly selected compiler output.
import { createServer } from 'node:http'
import { readFile, stat } from 'node:fs/promises'
import { extname, resolve, basename } from 'node:path'
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('./site/', import.meta.url))
let output = process.argv[2]
// Only command-line inputs may start a compiler. Never accept paths over HTTP.
if (output && /\.typ$/i.test(output)) {
  const source = resolve(output)
  await stat(source)
  const dir = mkdtempSync(resolve(tmpdir(), 'typst-preview-'))
  output = resolve(dir, basename(source).slice(0,-4) + '.pdf')
  const child = spawn(process.env.TYPST_BIN || 'typst', ['watch',source,output],
    {stdio:['ignore','inherit','inherit']})
  process.on('exit', () => {
    child.kill()
    rmSync(dir,{recursive:true,force:true})
  })
  child.on('error', error => { console.error(error.message); process.exit(1) })
  child.on('exit', code => process.exit(code ?? 1))
  for (const signal of ['SIGINT','SIGTERM']) {
    process.once(signal, () => process.exit(0))
  }
}
if (output && !/\.(docx|xlsx|pdf)$/i.test(output)) throw Error('Expected a .typ, PDF, DOCX or XLSX file')
const mime = { '.html':'text/html', '.mjs':'text/javascript', '.pdf':'application/pdf', '.js':'text/javascript', '.css':'text/css',
  '.wasm':'application/wasm', '.json':'application/json', '.ttf':'font/ttf',
  '.woff2':'font/woff2', '.svg':'image/svg+xml', '.png':'image/png' }
const host = '127.0.0.1:' + Number(process.env.PORT || 4717)
createServer(async (req, res) => {
  const end = (status, body) => { res.writeHead(status); res.end(body) }
  if (req.headers.host !== host || !['GET','HEAD'].includes(req.method)) return end(403)
  res.setHeader('Cross-Origin-Resource-Policy','same-origin')
  res.setHeader('X-Content-Type-Options','nosniff')
  try {
    const url = new URL(req.url, 'http://' + host)
    const path = decodeURIComponent(url.pathname)
    if (path === '/config') {
      res.setHeader('Content-Type','application/json')
      res.setHeader('Cache-Control','no-store')
      return end(200, JSON.stringify({ name:output && basename(output) }))
    }
    const live = path === '/output' && output
    const file = live || resolve(root, path === '/' ? 'index.html' : '.' + path)
    if (!live && !file.startsWith(root)) return end(403)
    const info = await stat(file, {bigint:true})
    if (!info.isFile()) return end(404)
    const tag = '"' + info.mtimeNs + '-' + info.size + '"'
    res.setHeader('ETag',tag)
    res.setHeader('Cache-Control','no-cache')
    if (req.headers['if-none-match'] === tag) return end(304)
    res.setHeader('Content-Type',mime[extname(file)] || 'application/octet-stream')
    end(200, req.method === 'HEAD' ? undefined : await readFile(file))
  } catch { end(404) }
}).listen(Number(host.split(':')[1]), '127.0.0.1', () => console.log('http://' + host))
