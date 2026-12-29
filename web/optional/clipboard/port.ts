import {ref} from 'vue'
export const revision=ref(0)
let port:MessagePort, serial=0
const replies=new Map<number,{resolve:(v:any)=>void,reject:(e:string)=>void}>()
export function attach(channel:MessagePort){
  port=channel
  port.onmessage=({data})=>{
    if(data.theme)document.documentElement.dataset.theme=data.theme
    if(data.refresh)revision.value++
    const call=replies.get(data.seq)
    if(!call)return
    replies.delete(data.seq)
    if(data.error)call.reject(data.error)
    else call.resolve(data.result)
  }
}
export function request<T=void>(op:string,params:object={}):Promise<T>{
  return new Promise((resolve,reject)=>{
    const seq=++serial
    const timeout=setTimeout(()=>{replies.delete(seq);reject('等待插件响应超时')},30000)
    replies.set(seq,{resolve:v=>{clearTimeout(timeout);resolve(v)},reject:e=>{clearTimeout(timeout);reject(e)}})
    try{port.postMessage({seq,action:{op,...params}})}
    catch{clearTimeout(timeout);replies.delete(seq);reject('无法发送请求')}
  })
}
