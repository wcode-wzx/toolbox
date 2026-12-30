<script setup lang="ts">
import {computed, onMounted, onUnmounted, ref, watch} from 'vue'
import {host, type Plugin} from './api'

const props=defineProps<{plugin?:Plugin, kind?:string, active?:boolean, visible?:boolean, started?:boolean, panel?:string, appearance?:{transparency:number,position:string}}>()
const mode=computed(()=>props.panel?'panel':props.kind?'summary':'workspace')
const version=computed(()=>props.panel||props.plugin?.version)
const frame=ref<HTMLIFrameElement>()
const visible=ref(!document.hidden)
const live=computed(()=>visible.value && (props.panel || props.active || (props.visible && props.started)))
const error=ref('')
let channel:MessagePort|undefined
let off:(()=>void)|undefined, disposed=false
let timeout:number|undefined
const theme=()=>document.documentElement.dataset.theme
const observer=new MutationObserver(()=>channel?.postMessage({theme:theme()}))
function clear(){
  clearTimeout(timeout)
  channel?.close()
  channel=undefined
}
watch(live,()=>{error.value=''})
watch(frame,()=>{
  clear()
  if(frame.value) timeout=window.setTimeout(()=>{if(!channel)error.value='插件界面未响应，请重新打开'},6000)
})
function connect(event:MessageEvent){
  if(!frame.value || !live.value || event.source!==frame.value.contentWindow || event.data!=='toolbox:ready' || channel)return
  clear()
  const {port1,port2}=new MessageChannel()
  channel=port1
  const view=mode.value==='summary'?'widget':mode.value
  port1.onmessage=async e=>{
    const {seq,action}=e.data??{}
    if(port1!==channel || !live.value || !Number.isSafeInteger(seq) || !action)return
    try{
      const result=await host('optional',{view,version:version.value,action})
      if(port1===channel){
        if(frame.value && (action.op==='stats' || (view==='panel' && action.op==='list')))frame.value.dataset.ready='true'
        port1.postMessage({seq,result})
      }
    }catch(err){if(port1===channel)port1.postMessage({seq,error:String(err)})}
  }
  if(view==='panel') frame.value.focus()
  frame.value.contentWindow?.postMessage({view,theme:theme(),appearance:props.appearance && {...props.appearance}},'*',[port2])
}
function visibility(){visible.value=!document.hidden}
onMounted(async()=>{
  window.addEventListener('message',connect)
  document.addEventListener('visibilitychange',visibility)
  observer.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']})
  // Panel results are frozen for this invocation so new clips cannot renumber shortcuts.
  if(props.panel)return
  off=await window.__TAURI__?.event.listen<string>('optional:changed',e=>{
    if(e.payload==='clipboard')channel?.postMessage({refresh:true})
  }).catch(()=>undefined)
  if(disposed)off?.()
})
onUnmounted(()=>{
  disposed=true
  off?.()
  clear()
  observer.disconnect()
  window.removeEventListener('message',connect)
  document.removeEventListener('visibilitychange',visibility)
})
</script>
<template>
  <div class="optional" :class="mode">
    <p v-if="mode==='summary' && !started">打开插件后查看统计</p>
    <p v-else-if="error" role="alert">{{error}} <button class="outline" @click="error=''">重试</button></p>
    <iframe v-else-if="live" ref="frame" sandbox="allow-scripts" title="剪贴板"
      :src="'toolbox-ui://localhost/clipboard/'+version+'/index.html'" />
  </div>
</template>
<style scoped>
.optional,iframe{border:0;width:100%;height:100%;display:block}
.panel>p{padding:18px;background:var(--surface);border-radius:18px}
.summary.optional{height:92px;min-height:0;background:none;padding:0;box-shadow:none;border:0}
</style>
