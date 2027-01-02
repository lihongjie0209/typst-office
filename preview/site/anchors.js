// A PDF cluster is [first column, exclusive end, x, y, width, height].
// Geometry uses millionths of a page. One ligature can cover several columns.
function clusterPoint(anchor, [column,endColumn,x,y,w,h]) {
  const {file,line,page}=anchor
  return {file,line,column,endColumn,page,
    x:x/1e6,y:y/1e6,w:w/1e6,h:h/1e6}
}

// Number occurrences in document order, independently of the viewport.
// Without an explicit occurrence prefer the nearest page of an equal match.
export function findAnchor(anchors,{file,line,column=1,occurrence},currentPage) {
  if (occurrence!=null && (!Number.isSafeInteger(occurrence) || occurrence<1)) return
  let distance=Infinity, pageDistance=Infinity, index=0, best
  function consider(anchor,start,end,cluster) {
    const gap=Math.max(start-column,column-end+1,0)
    if (gap>distance) return
    if (gap<distance) {
      distance=gap
      index=0
      best=undefined
      pageDistance=Infinity
    }
    index++
    const away=Math.abs((anchor.page||0)-(currentPage||0))
    if (occurrence!=null ? index!==occurrence : away>=pageDistance) return
    best=cluster ? clusterPoint(anchor,cluster) : anchor
    pageDistance=away
  }
  for (const anchor of anchors) {
    if (anchor.file!==file || anchor.line>line || (anchor.endLine??anchor.line)<line) continue
    if (anchor.glyphs?.length) {
      for (const cluster of anchor.glyphs) {
        consider(anchor,cluster[0],cluster[1],cluster)
      }
    } else {
      const start=line===anchor.line ? anchor.column : 1
      const end=line===(anchor.endLine??anchor.line) ? anchor.endColumn??start+1 : Infinity
      consider(anchor,start,end)
    }
  }
  return best
}

// Prefer small text targets over surrounding backgrounds or table borders.
export function hitAnchor(anchors,page,x,y) {
  let best, area=Infinity
  function consider(p) {
    if (p.w*p.h<area && x>=p.x && x<=p.x+p.w && y>=p.y && y<=p.y+p.h) {
      best=p
      area=p.w*p.h
    }
  }
  for (const p of anchors) {
    if (p.page!==page || x<p.x || x>p.x+p.w || y<p.y || y>p.y+p.h) continue
    for (const cluster of p.glyphs||[]) consider(clusterPoint(p,cluster))
    consider(p)
  }
  return best
}
