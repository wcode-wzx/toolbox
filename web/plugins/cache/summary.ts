import {shallowRef} from 'vue'

// The widget receives only aggregate data. No paths, command arguments or scan tokens.
export const summary=shallowRef<{
  busy:string
  failed:boolean
  scannedAt:number
  bytes:number
  free:number|null
  count:number
  rescan?:()=>Promise<void>
}>()

export function bytes(n=0) {
  let i=0
  while(n>=1024 && i<4){n/=1024;i++}
  return n.toFixed(i?1:0)+' '+['B','KB','MB','GB','TB'][i]
}
export const dateLabel=(seconds:number)=>seconds?new Date(seconds*1000).toLocaleString('zh-CN',{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit'}):'—'
