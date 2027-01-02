// Serve only the packaged demo and one explicitly selected compiler output.
import { createServer } from 'node:http'
import { readFile, stat } from 'node:fs/promises'
import { extname, resolve, basename } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('./site/', import.meta.url))
const output = process.argv[2]
if (output && !/\.(docx|xlsx)$/i.test(output)) throw Error('Expected a DOCX or XLSX output path')
const mime = { '.html':'text/html', '.js':'text/javascript', '.css':'text/css',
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
