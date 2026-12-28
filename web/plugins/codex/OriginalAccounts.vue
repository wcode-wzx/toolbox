<script setup lang="ts">
import {computed,onBeforeUnmount,onMounted,ref,watch} from 'vue'
import {ContactRound,Eye,EyeOff,LockKeyhole,Search,Trash2,X} from 'lucide-vue-next'
import {action,type Model} from './api'
import type {Session} from './session'
const {s,m}=defineProps<{s:Session;m:Model}>()
const editor=ref<HTMLDialogElement>()
const query=ref(''),paste=ref(''),failure=ref(''),pending=ref(false)
const rows=computed(()=>m.originals.map((value,i)=>({...value,i})).filter(r=>r.label.toLowerCase().includes(query.value.trim().toLowerCase())))
const labels=['账号','密码','2FA','邮件 URL']
const index=ref<number|null>(null),fields=ref(['','','',''])
const shown=ref(-1),value=ref('')
let hideTimer:number,closeTimer:number,token=0
function hide(){
  clearTimeout(hideTimer)
  value.value=''
  shown.value=-1
}
function clear(){
  token++
  hide()
  clearTimeout(closeTimer)
  fields.value=['','','','']
  pending.value=false
  paste.value=failure.value=''
  editor.value?.close()
}
function idle(){
  clearTimeout(closeTimer)
  closeTimer=window.setTimeout(clear,120000)
}
function open(i:number|null=null){
  clear()
  index.value=i
  editor.value?.showModal()
  idle()
}
defineExpose({open})
async function parse(){
  const seq=token
  pending.value=true;failure.value=''
  try {
    const result=await action<string[]>('originalParse',s.payload({text:paste.value}))
    if(seq===token){fields.value=result;paste.value='';hide()}
  }catch(e){if(seq===token)failure.value=String(e)}
  finally{if(seq===token)pending.value=false}
}
async function show(i:number){
  if (shown.value===i){hide();return}
  hide()
  const seq=token
  failure.value='';pending.value=true
  try{
    const content=fields.value[i] || (index.value==null?'':await action<string>('originalField',s.payload({index:index.value,field:i})))
    if(seq!==token || !s.active || !editor.value?.open || !document.hasFocus())return
    shown.value=i
    value.value=content
    hideTimer=window.setTimeout(hide,15000)
  }catch(e){if(seq===token)failure.value=String(e)}
  finally{if(seq===token)pending.value=false}
}
function origin(text:string){
  try {
    const u=new URL(text)
    return u.protocol==='https:' ? u.origin+' · '+u.searchParams.size+' 个参数':''
  }catch{return ''}
}
async function save(){
  hide()
  const seq=token
  const ok=await s.run('originalSave',{index:index.value,fields:[...fields.value]})
  if(seq!==token)return
  if(ok)clear()
  else {failure.value=s.error;s.error=''}
}
onMounted(()=>window.addEventListener('blur',hide))
onBeforeUnmount(()=>{window.removeEventListener('blur',hide);clear()})
watch(()=>s.active,on=>{if(!on)clear()})
</script>
<template>
  <div class="cx-notice"><LockKeyhole/><span>仅保存在本机，文件未额外加密。资料不参与登录或导出，链接只作文本保存。</span></div>
  <div v-if="m.originals.length" class="cx-toolbar">
    <label class="cx-search"><Search/><input v-model="query" type="search" placeholder="搜索脱敏账号"></label>
    <p>共 {{rows.length}} 条</p>
  </div>
  <div v-if="rows.length" class="cx-panel">
    <div v-for="r in rows" :key="r.i" class="line"><ContactRound/><strong class="info">{{r.label}}</strong>
      <span class="badge" :class="{live:r.status==='已匹配'}">{{r.status}}</span>
      <button class="outline" :disabled="!!s.busy" @click="open(r.i)">查看 / 编辑</button>
      <button class="error" title="删除原始账号" :disabled="!!s.busy" @click="s.run('originalDelete',{index:r.i})"><Trash2/></button>
    </div>
  </div>
  <div v-else class="empty"><ContactRound/><h3>{{query?'没有匹配的资料':'暂无原始账号'}}</h3>
    <p>{{m.demo?'隔离示例不会读取或写入本机私密资料。':'可单独记录账号资料，列表只显示脱敏名称和匹配状态。'}}</p>
  </div>
  <dialog ref="editor" aria-label="原始账号资料" @cancel.prevent="clear" @keydown="idle" @pointerdown="idle" @input="idle">
    <header><h2>{{index==null?'新增原始账号':m.originals[index]?.label}}</h2><button @click="clear" title="关闭"><X/></button></header>
    <p>一次只显示一个字段，15 秒后或失焦时隐藏。闲置 2 分钟后关闭。{{index!=null?'留空的字段保留原值。':''}}</p>
    <form @submit.prevent="save" autocomplete="off">
      <div class="tools"><input type="password" v-model="paste" autocomplete="new-password" placeholder="账号----密码----2FA----邮件 URL" maxlength="8256">
        <button type="button" class="outline" :disabled="pending || !paste" @click="parse">解析到下方</button></div>
      <label v-for="(label,i) in labels" :key="i">{{label}}
        <span class="tools"><input type="password" v-model="fields[i]" :required="index==null" autocomplete="new-password" :placeholder="index==null?'请输入'+label:'留空保留原值'" @input="hide">
          <button type="button" :disabled="pending || (!fields[i] && index==null)" :aria-label="'查看'+label" @click="show(i)"><EyeOff v-if="shown===i"/><Eye v-else/></button></span>
        <span v-if="shown===i" class="cx-field">{{value}}</span>
        <span v-if="i>=2 && origin(fields[i] || (shown===i?value:''))">{{origin(fields[i] || value)}}</span>
      </label>
      <p v-if="failure" role="alert" class="error">{{failure}}</p>
      <div class="actions"><button type="button" @click="clear">取消</button><button class="primary" :disabled="pending || !!s.busy || !fields.some(Boolean)">保存资料</button></div>
    </form>
  </dialog>
</template>
