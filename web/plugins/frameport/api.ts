import {createApi} from '../../src/api'

export const invoke = createApi('frameport')
export function action<T = void>(op:string, data:Record<string,unknown> = {}) {
  return invoke<T>('action', {op, data})
}
export interface Profile { host:string; user:string; fingerprint:string }
export interface CameraInfo {
  model:string; firmware:string; legacy?:boolean; small?:boolean; dual:boolean; canDelete:boolean
  source?:string; saved?:Profile; saveError?:string
}
export const phases = {
  running:'正在传输', paused:'已暂停', cancelling:'正在取消', cancelled:'已取消', failed:'传输失败', sending:'正在导入', done:'已完成',
}
export interface Job {
  local:boolean; send:boolean; total:number; completed:number; current:string; phase:keyof typeof phases; error:string
}
export interface Status {
  pixcake?:{live:boolean; project:string; sent:number; error:string}
  info:CameraInfo|null; demo:boolean; auto:boolean; revision:number; last:string; error:string
  busy:boolean; browsing:boolean; job:Job|null
}
export function pending(job?:Job|null) {
  return !!job && !['done','cancelled'].includes(job.phase)
}
export function bytes(size:number) {
  const unit = Math.min(3, Math.max(0, Math.floor(Math.log2(size || 1)/10)))
  return (size/1024**unit).toFixed(unit ? 1 : 0) + ' ' + ['B','KB','MB','GB'][unit]
}
