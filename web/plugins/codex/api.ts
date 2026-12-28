import {createApi} from '../../src/api'
const invoke=createApi('codex')
export type Data=Record<string,unknown>
export function action<T=void>(op:string,data:Data={}) {
  return invoke<T>('action',{op,data})
}
export interface Limit {minutes:number;remaining:number;resets:number|null}
export interface Card {
  id:string;title:string;alias:string|null;kind:string;plan:string|null;workspace:string|null
  group:string;pinned:boolean;tags:string;used:number|null;added:number|null;expires:number|null
  limits:Limit[]|null;cached:boolean;checked:number|null;saved:boolean;indexed:boolean
  roots:[string[]|null,string[]|null]|null;desktop:string|null
}
export interface Entry {id:string;name:string;codex_home:string;sqlite_home:string;last_used:string|null}
export interface Client {auto_start:boolean;offer_quit:boolean;path:string|null}
export interface Source {
  id:string;title:string;owner:string;created:string|null;count:number
  rows:{path:string;status:'Add'|'Shared'|'Keep'|'Missing'|'NoAccess'|'Unsupported'}[]
}
export interface History {
  id:string;created:string;owner:string;source:string;kind:string;phase:'Prepared'|'JsonWritten'|'Complete'|'RolledBack'
  paths:string[];backup:string;pending:boolean;undoable:boolean
}
export interface Model {
  revision:string;demo:boolean;ready:boolean;autoSave:boolean;workspace:Entry;entries:Entry[];vault:string
  cards:Card[];hidden:{id:string;title:string}[];originals:{label:string;status:string}[]
  issue:string|null;queried:boolean;current:string|null;limited:boolean;owner:string|null;roots:string[]
  canWrite:boolean;consistent:boolean;pending:boolean;conflict:{json:string;sqlite:string}|null
  process:string|null;processes:{label:string;host:boolean;desktop:boolean}[]
  errors:string[];warnings:string[];diagnostic:string[];sources:Source[];history:History[];client:Client
  failure?:string;message?:string
}
export interface Progress {
  op:string;browser:boolean;switch:{step:number;labels:string[];skipped:boolean[];canCancel:boolean}|null
}
export interface Summary {
  total:number;available:number;projects:number|null;pending:boolean;demo:boolean
  weeklyRemaining:number|null;fiveHourRemaining:number|null
}
export const short=(id:string)=>id==='signed-out'?'未登录':id.slice(0,10)+'…'
export const stamp=(seconds:number|null)=>seconds?new Date(seconds*1000).toLocaleString('zh-CN',{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit'}):'未知'
