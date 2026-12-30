import type {AtlasLink, AtlasSnapshot} from '@/api/atlasData'

export type Tile = {type:'file'|'dir'|'repo'|'group';name:string;repo?:string;path:string;n:number;children?:Tile[]}
export type Selection = {label:string;items:AtlasLink[];node?:Tile}
export type Frame = {repo?:string;zoom:number;path:string;back:boolean}
export type Hint = {x:number;y:number;label:string;description:string}
type AtlasEvents = {
  frame:(frame:Frame)=>void
  hint:(hint:Hint|null)=>void
  select:(selection:Selection|null)=>void
}
export function mountAtlas(canvas:HTMLCanvasElement,snapshot:AtlasSnapshot,events:AtlasEvents):{
  detail(repo:string,files:string[],edges:AtlasLink[]):void
  back():void; dismiss():void; enter(tile:Tile):void
  go(repo:string,path:string):void
  fit():void; scale(factor:number):void; edges(show:boolean):void
  filter(links:AtlasLink[],emphasis:boolean,pending:boolean):void
  dispose():void
}
