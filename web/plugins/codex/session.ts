import {computed,onActivated,onDeactivated,onMounted,reactive,ref,shallowRef,watch} from 'vue'
import {action,type Data,type Model,type Progress} from './api'
export type Page='accounts'|'originals'|'workspaces'|'settings'
export type Tab='list'|'restore'|'history'|'diagnostics'
export function useSession(visible:()=>boolean) {
  const mounted=ref(true),active=computed(()=>visible() && mounted.value)
  onActivated(()=>mounted.value=true)
  onDeactivated(()=>mounted.value=false)
  const page=ref<Page>('accounts'),tab=ref<Tab>('list')
  const model=shallowRef<Model>()
  const busy=ref(''),error=ref(''),message=ref(''),progress=ref<Progress>()
  const login=computed(()=>['add','login'].includes(busy.value))
  const payload=(data:Data={})=>({...data,revision:model.value?.revision})
  async function run(op:string,data:Data={}) {
    if (busy.value) return false
    busy.value=op
    message.value=error.value=''
    try {
      const next=await action<Model>(op,payload(data))
      model.value=next
      error.value=next.failure || ''
      message.value=next.message || ''
      if (['demo','local','select','paths'].includes(op) && !next.failure) {
        page.value='accounts'
        tab.value='list'
      }
      return !next.failure
    } catch(e) { error.value=String(e); return false }
    finally {busy.value='';progress.value=undefined}
  }
  async function control(op:'cancel'|'browser'){
    try {await action(op)} catch(e){error.value=String(e)}
  }
  function navigate(to:Page,section:Tab='list'){
    page.value=to
    tab.value=section
    error.value=message.value=''
  }
  const refresh=()=>run('refresh')
  watch([busy,active],([op,on],_,cleanup)=>{
    if (!on || !['switch','login','add'].includes(op)) return
    let stopped=false,timer:number
    cleanup(()=>{stopped=true;clearTimeout(timer)})
    async function update(){
      const result=await action<Progress|null>('progress').catch(()=>null)
      if (!stopped){
        if (result?.op===op) progress.value=result
        timer=window.setTimeout(update,350)
      }
    }
    update()
  })
  watch(active,(on,_,cleanup)=>{
    if (!on) return
    const key=(e:KeyboardEvent)=>{
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase()==='r'){
        e.preventDefault()
        if (!document.querySelector('dialog[open]')) refresh()
      }
    }
    window.addEventListener('keydown',key)
    cleanup(()=>window.removeEventListener('keydown',key))
  },{immediate:true})
  onMounted(async()=>{
    if (await run('scan') && model.value?.ready && !model.value.demo && !model.value.queried && active.value) await refresh()
  })
  return reactive({page,tab,active,model,busy,login,error,message,progress,run,navigate,control,refresh,payload})
}
export type Session=ReturnType<typeof useSession>
