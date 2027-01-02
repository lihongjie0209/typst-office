// Compare actual pixels, including edge tiles. Never clear a retained canvas.
export function paint(canvas, result, previous, ratio) {
  const image = result.canvas
    ? result.canvas.getContext('2d').getImageData(0,0,result.canvas.width,result.canvas.height)
    : new ImageData(new Uint8ClampedArray(result.rgba), result.w, result.h)
  const {width,height} = image
  const pixels = new Uint32Array(image.data.buffer)
  const totalTiles = Math.ceil(width/128)*Math.ceil(height/128)
  const ctx = canvas.getContext('2d')
  canvas.style.width = width/ratio + 'px'
  if (!previous || canvas.width !== width || canvas.height !== height) {
    canvas.width = width
    canvas.height = height
    ctx.putImageData(image,0,0)
    return {pixels,updatedTiles:totalTiles,totalTiles}
  }
  let updatedTiles = 0
  for (let y=0;y<height;y+=128) {
    nextTile: for (let x=0;x<width;x+=128) {
      const w = Math.min(128,width-x), h = Math.min(128,height-y)
      for (let j=y;j<y+h;j++) {
        for (let i=j*width+x,end=i+w;i<end;i++) {
          if (previous[i]!==pixels[i]) {
            ctx.putImageData(image,0,0,x,y,w,h)
            updatedTiles++
            continue nextTile
          }
        }
      }
    }
  }
  return {pixels,updatedTiles,totalTiles}
}
