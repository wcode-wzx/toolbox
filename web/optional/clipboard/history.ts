import {computed, onUnmounted, ref, shallowRef, watch, type Ref} from 'vue'
import {request} from './port'

export type Row = {id:number,preview:string,link:boolean,stamp:number,starred:boolean}
const pageSize = 40

// One in-flight read per channel. Superseded results never become selectable.
function latest<T>(read:()=>Promise<T>, apply:(data:T)=>void, fail:(error:string)=>void){
  let version=0, running=false, queued=false, timer:number
  function cancel(){
    clearTimeout(timer)
    ++version
    queued=false
  }
  async function run(){
    if(running){queued=true;return}
    const current=version
    running=true
    try{
      const data=await read()
      if(version===current)apply(data)
    }catch(e){
      if(version===current)fail(String(e))
    }finally{
      running=false
      if(queued){queued=false;void run()}
    }
  }
  onUnmounted(cancel)
  return {cancel, schedule(delay:number){
    cancel()
    if(delay)timer=window.setTimeout(run,delay)
    else void run()
  }}
}

export function usePanelHistory(expanded:Ref<boolean>){
  const rows=shallowRef<Row[]>([])
  const query=ref(''),filter=ref('all'),offset=ref(0),more=ref(false)
  const cursor=ref(0),loading=ref(false),error=ref('')
  const current=computed(()=>rows.value[cursor.value])
  const text=ref(''),previewError=ref(''),reading=ref(false),truncated=ref(false)
  let compact=true
  const list=latest(
    ()=>request<{items:Row[],more:boolean}>('list',{filter:filter.value,q:query.value,offset:offset.value}),
    data=>{
      if(!data.items.length && offset.value){
        offset.value=0
        refresh()
        return
      }
      rows.value=data.items
      more.value=data.more
      loading.value=false
    },
    message=>{error.value=message;loading.value=false}
  )
  const preview=latest(
    ()=>request<string|{text:string,truncated:boolean}>('preview',{id:current.value.id,compact}),
    value=>{
      text.value=typeof value==='string'?value:value.text
      truncated.value=typeof value!=='string' && value.truncated
      reading.value=false
    },
    message=>{previewError.value=message;reading.value=false}
  )
  function fullText(){
    if(!truncated.value || reading.value || !current.value)return
    compact=false
    reading.value=true
    preview.schedule(0)
  }
  function refresh(delay=0){
    error.value=''
    loading.value=true
    rows.value=[]
    cursor.value=0
    more.value=false
    list.schedule(delay)
  }
  function page(by:number){
    if(loading.value || (by<0 ? !offset.value : !more.value))return
    offset.value+=by*pageSize
    refresh()
  }
  watch([query,filter],([q],[old])=>{
    offset.value=0
    refresh(q && q!==old ? 120 : 0)
  })
  watch(()=>expanded.value ? current.value?.id : undefined,(id,old)=>{
    text.value=''
    truncated.value=false
    compact=true
    previewError.value=''
    reading.value=id!=null
    if(id==null)preview.cancel()
    else preview.schedule(old==null ? 0 : 75)
  })
  return {rows,query,filter,offset,more,cursor,current,loading,error,text,previewError,reading,
    refresh,page,truncated,fullText,pageNumber:computed(()=>offset.value/pageSize+1)}
}
