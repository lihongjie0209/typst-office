export type Source = {file:string; line:number; column:number}
export type Cell = {sheet:number; row:number; col:number}
export type TextBox = {page:number; x:number; y:number; w:number; h:number}
export interface SourceMap {
  locations: (Source & (Cell | TextBox | {text:string}))[]
  pages?: string[]
  files?: {file:string; text:string}[]
}
export interface PreviewState {
  readonly name:string
  readonly format:'pdf'|'docx'|'xlsx'
  readonly page:number
  readonly pageCount:number
  readonly zoom:number
  readonly updatedTiles:number
  readonly totalTiles:number
  readonly continuous:boolean
  readonly reusedPages:number
  readonly skipped:boolean
  readonly updatedCells:number|null
  readonly missing:number
}
type Data = Blob | Uint8Array | ArrayBuffer
type Result = Promise<PreviewState|null>
export interface Preview {
  readonly state:PreviewState|null
  open(name:string,data:Data,map?:SourceMap):Result
  refresh(data:Data,map?:SourceMap):Result
  patch(changes:(Cell & {value:string|number})[],map?:SourceMap):Promise<boolean>
  goToPage(page:number):Result
  setContinuous(enabled:boolean):Result
  setZoom(zoom:number):Result
  jumpToSource(point:Source):Promise<boolean>
  destroy():void
}
export function createPreview(stage:HTMLElement):Preview
