export type Source = {file:string; line:number; column:number; endLine?:number; endColumn?:number}
export type Cell = {sheet:number; row:number; col:number}
export type TextBox = {page:number; x:number; y:number; w:number; h:number; glyphs?:number[][]}
export interface SourceMap {
  locations: (Source & (Cell | TextBox | {text:string}))[]
  pages?: string[]
  native?: boolean
  version?: string
  sizes?: {widthPt:number; heightPt:number}[]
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
  readonly native:boolean
  readonly continuous:boolean
  readonly reusedPages:number
  readonly skipped:boolean
  readonly layoutChanges:number
  readonly updatedCells:number|null
  readonly missing:number
}
type Data = Blob | Uint8Array | ArrayBuffer
type Result = Promise<PreviewState|null>
export type LayoutChange = {sheet:number; layout:'width'|'height'; index:number; size:number} |
  (Cell & {layout:'fill'; color:string})
export interface Preview {
  readonly state:PreviewState|null
  open(name:string,data:Data,map?:SourceMap):Result
  refresh(data:Data,map?:SourceMap):Result
  patch(changes:(Cell & ({value:string|number}|{formula:string;previousFormula:string}))[] | LayoutChange[],map?:SourceMap):Promise<boolean>
  goToPage(page:number):Result
  setContinuous(enabled:boolean):Result
  setZoom(zoom:number):Result
  jumpToSource(point:Source & {occurrence?:number}):Promise<boolean>
  destroy():void
}
export function createPreview(stage:HTMLElement):Preview
