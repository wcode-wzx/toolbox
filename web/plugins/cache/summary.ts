import {shallowRef} from 'vue'

// The workspace owns scanning. Only aggregate figures live outside it.
export const summary=shallowRef<{
  busy:string
  failed:boolean
  scannedAt:number
  bytes:number
  count:number
}>()

export function bytes(n=0) {
  let i=0
  while(n>=1024 && i<4){n/=1024;i++}
  return n.toFixed(i?1:0)+' '+['B','KB','MB','GB','TB'][i]
}
