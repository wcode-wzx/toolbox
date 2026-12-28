<script setup lang="ts">
import {useSleeping} from '../../src/activity'
const sleeping = useSleeping()
import {computed,onBeforeUnmount,reactive,ref,watch} from 'vue'
import {Search,Eye,EyeOff,Pin,SlidersHorizontal,X,UserRound,ChevronRight,LogIn,ArrowLeftRight,ShieldCheck,CalendarClock,FolderOpen,Copy,Check} from 'lucide-vue-next'
import {action,short,stamp,type Card,type Model,type Limit} from './api'
import type {Session} from './session'

const {s,m}=defineProps<{s:Session;m:Model}>()
const query=ref(''),filter=ref('全部'),group=ref(''),tag=ref(''),sort=ref('当前优先'),more=ref(false)
const emails=ref<Record<string,string>>({})
const revealed=computed(()=>Object.keys(emails.value).length>0)
const showHidden=ref(false),dialog=ref<HTMLDialogElement>(),detail=ref<Card>()
const form=reactive({name:'',tags:'',group:'',pinned:false})
const now=ref(Date.now()/1000)
const variants=['全部','当前','可切换','待授权','异常','历史','即将到期','已到期']
const orders=['当前优先','剩余额度','最早到期','最近使用','最近添加','名称']
const groups=computed(()=>[...new Set(m.cards.map(c=>c.group).filter(Boolean))])
const split=(v:string)=>v.split(/[,，、\s]+/).filter(Boolean)
const tags=computed(()=>[...new Set(m.cards.flatMap(c=>split(c.tags)))])
const title=(c:Card)=>emails.value[c.id] || c.title
const left=(c:Card)=>c.expires==null?Infinity:c.expires-now.value
const matches=(c:Card,v:string)=>v==='全部'||v===c.kind||(v==='即将到期' && left(c)>0 && left(c)<=604800)||(v==='已到期' && left(c)<=0)
const count=(v:string)=>m.cards.filter(c=>matches(c,v)).length
const limits=(c:Card)=>c.limits?.filter(w=>!w.resets || w.resets>now.value) || []
const remaining=(c:Card)=>Math.min(...limits(c).map(w=>w.remaining))
const label=(w:Limit)=>w.minutes===10080?'每周':w.minutes%1440===0?w.minutes/1440+' 天':w.minutes%60===0?w.minutes/60+' 小时':w.minutes+' 分钟'
const sorted=computed(()=>{
  const keyword=query.value.trim().toLowerCase()
  return m.cards.filter(c=>matches(c,filter.value) && (!group.value || c.group===group.value) && (!tag.value || split(c.tags).includes(tag.value))
    && [title(c),c.alias,c.workspace,c.id,c.plan,c.group,c.tags].some(text=>text?.toLowerCase().includes(keyword)))
    .sort((a,b)=>{
      if (a.pinned!==b.pinned) return Number(b.pinned)-Number(a.pinned)
      switch(sort.value){
        case '剩余额度': return remaining(a)-remaining(b)
        case '最早到期': return left(a)-left(b)
        case '最近使用': return (b.used || 0)-(a.used || 0)
        case '最近添加': return (b.added || 0)-(a.added || 0)
        case '名称': return title(a).localeCompare(title(b),'zh-CN')
        default:return Number(b.kind==='当前')-Number(a.kind==='当前')
      }
    })
})
const initials=(c:Card)=>(c.alias || c.title).slice(0,1).toUpperCase()
const color=(c:Card)=>c.kind==='当前'?'blue':['violet','teal','orange','blue'][parseInt(c.id.slice(-2),16)%4 || 0]
const copied=ref(false)
function reset(){filter.value='全部';query.value=group.value=tag.value=''}
function edit(c:Card){
  detail.value=c
  copied.value=false
  Object.assign(form,{name:c.alias || '',group:c.group,tags:c.tags,pinned:c.pinned})
  dialog.value?.showModal()
}
function invoke(op:string,extra:Record<string,unknown>={}){
  dialog.value?.close()
  s.run(op,{id:detail.value?.id,...extra})
}
async function copy(){
  try { await navigator.clipboard.writeText(detail.value!.id);copied.value=true }
  catch { s.error='无法使用剪贴板，请手动复制标识。';dialog.value?.close() }
}
let token=0
function mask(){token++;emails.value={}}
async function toggle(){
  if (revealed.value){mask();return}
  const id=++token
  try {
    const names=await action<Record<string,string>>('emails',s.payload())
    if (id!==token || !s.active) return
    emails.value=names
    if (!revealed.value) s.message='当前会话没有提供完整邮箱。'
  }catch(e){s.error=String(e)}
}
watch(()=>m.revision,mask)
watch(()=>s.active,(active,_,cleanup)=>{
  if (!active){ mask();dialog.value?.close();return }
  now.value=Date.now()/1000
  const timer=window.setInterval(()=>now.value=Date.now()/1000,15000)
  window.addEventListener('blur',mask)
  cleanup(()=>{window.removeEventListener('blur',mask);clearInterval(timer)})
},{immediate:true})
onBeforeUnmount(mask)
</script>
<template>
  <div v-if="m.issue || m.limited" class="cx-notice warn">{{m.issue || '当前 CLI 只提供部分会话信息。'}}</div>
  <div class="cx-toolbar">
    <label class="cx-search"><Search/><input type="search" v-model="query" aria-label="搜索账号" placeholder="搜索账号、备注或标签"></label>
    <select v-model="sort" aria-label="账号排序"><option v-for="v in orders" :key="v">{{v}}</option></select>
    <button class="outline" :aria-pressed="more" @click="more=!more"><SlidersHorizontal/>筛选</button>
    <button class="outline" :disabled="!!s.busy" :title="revealed?'隐藏邮箱':'显示邮箱'" @click="toggle"><EyeOff v-if="revealed"/><Eye v-else/></button>
    <button v-if="m.hidden.length" class="outline" @click="showHidden=!showHidden">已隐藏 {{m.hidden.length}}</button>
  </div>
  <div v-if="more" class="cx-toolbar">
    <select v-model="group" aria-label="分组"><option value="">全部分组</option><option v-for="v in groups" :key="v">{{v}}</option></select>
    <select v-model="tag" aria-label="标签"><option value="">全部标签</option><option v-for="v in tags" :key="v">{{v}}</option></select>
    <select v-model="filter" aria-label="状态"><option v-for="v in variants" :key="v">{{v}}</option></select>
    <button @click="reset">清除筛选</button>
  </div>
  <div v-if="showHidden && m.hidden.length" class="cx-panel">
    <div v-for="h in m.hidden" :key="h.id" class="line"><span>{{h.title}}</span><button class="outline" :disabled="!!s.busy" @click="s.run('unhide',{id:h.id})">取消隐藏</button></div>
  </div>
  <div class="cx-tabs">
    <template v-for="v in variants" :key="v">
      <button v-if="v==='全部' || count(v) || filter===v" :aria-pressed="filter===v" @click="filter=v">{{v}}<small>{{count(v)}}</small></button>
    </template>
  </div>
  <div v-if="!m.current && m.queried && !m.demo && !m.cards.some(c=>c.kind==='当前')" class="cx-notice">
    <span>当前工作区未登录</span><button class="outline" :disabled="!!s.busy" @click="s.run('login')"><LogIn/>登录 Codex</button>
  </div>
  <div v-if="sorted.length" class="cx-cards">
    <article v-for="c in sleeping ? [] : sorted" :key="c.id || c.title" class="cx-account" :class="{current:c.kind==='当前'}">
      <div class="tools">
        <div class="cx-avatar" :class="color(c)">{{initials(c)}}</div>
        <div class="info">
          <h3 :title="title(c)"><Pin v-if="c.pinned"/>{{c.alias || title(c)}}</h3>
          <p>{{[c.alias && title(c)!==c.alias ? title(c) : c.workspace || short(c.id),c.plan?.toUpperCase(),c.group].filter(Boolean).join(' · ')}}</p>
        </div>
        <span class="badge" :class="{live:c.kind==='当前' || c.kind==='可切换',error:c.kind==='异常'}">{{c.kind}}</span>
      </div>
      <div class="cx-quotas">
        <div v-for="w in limits(c)" :key="w.minutes" class="cx-quota">
          <div><span>{{label(w)}} · {{c.cached?'上次剩余':'剩余'}}</span><strong>{{w.remaining}}%</strong><p v-if="w.resets">{{stamp(w.resets)}} 重置</p></div>
          <div class="cx-meter"><div :class="{low:w.remaining<=20}" :style="{width:w.remaining+'%'}"/></div>
        </div>
        <p v-if="!limits(c).length">{{c.kind==='历史'?'历史记录未提供额度信息':'暂无有效额度，刷新后查看'}}</p>
      </div>
      <footer>
        <p v-if="c.expires" :class="{warn:left(c)<=604800}"><CalendarClock/>{{left(c)<=0?'已到期':new Date(c.expires*1000).toLocaleDateString('zh-CN')+' 到期'}}</p>
        <p v-else-if="c.saved"><ShieldCheck/>本机已保存</p>
        <p v-else-if="c.roots"><FolderOpen/>{{c.roots[0]?.length ?? c.roots[1]?.length ?? 0}} 个目录</p>
        <p v-else>到期时间未知</p>
        <button :disabled="!c.id || !!s.busy" class="cx-detail" @click="edit(c)">账号详情<ChevronRight/></button>
        <button v-if="!m.demo && c.kind==='可切换'" class="primary" :disabled="!!s.busy || !m.queried" @click="s.run('switch',{id:c.id})"><ArrowLeftRight/>一键切换</button>
        <button v-else-if="!m.demo && c.kind==='待授权'" class="outline" :disabled="!!s.busy" @click="s.run('add',{id:c.id})">重新授权</button>
      </footer>
    </article>
  </div>
  <div v-else class="empty">
    <UserRound/><h3>{{m.cards.length?'没有匹配的账号':'暂无账号卡片'}}</h3>
    <p>{{m.cards.length?'尝试其他搜索词或筛选条件。':'添加账号后，可以查看额度并在本机切换登录。'}}</p>
    <button class="outline" v-if="m.cards.length" @click="reset">清除筛选</button>
    <button v-else-if="!m.demo" class="outline" @click="s.navigate('workspaces')">检查工作区</button>
  </div>
  <dialog ref="dialog" aria-label="账号详情">
    <template v-if="detail">
      <header><h2>账号详情</h2><button aria-label="关闭" @click="dialog?.close()"><X/></button></header>
      <div class="tools"><strong>{{title(detail)}}</strong><span class="badge">{{detail.kind}}</span></div>
      <div class="cx-id"><code>{{detail.id}}</code><button title="复制标识" @click="copy"><Check v-if="copied"/><Copy v-else/></button></div>
      <form @submit.prevent="invoke('edit',{...form})">
        <label>备注<input v-model="form.name" maxlength="24" placeholder="方便辨认的名称"></label>
        <div class="tools"><label>分组<input v-model="form.group" maxlength="48"></label><label>标签<input v-model="form.tags" maxlength="160" placeholder="用逗号分隔"></label></div>
        <label class="cx-check"><input type="checkbox" v-model="form.pinned">置顶这张卡片</label>
        <details v-if="detail.roots"><summary>桌面目录记录</summary>
          <p>{{detail.desktop}}</p>
          <template v-for="(roots,i) in detail.roots" :key="i"><div v-if="i===0 || JSON.stringify(roots)!==JSON.stringify(detail.roots[0])">
            <strong>{{i===0?'JSON':'SQLite'}}</strong><p v-for="path in roots" :key="path">{{path}}</p>
          </div></template>
        </details>
        <details v-if="!m.demo">
          <summary>登录、导出与移除</summary>
          <div class="cx-wrap">
            <button type="button" v-if="detail.kind==='当前'" class="outline" @click="invoke('saveLogin')">{{detail.saved?'更新登录':'保存登录'}}</button>
            <button type="button" v-else class="outline" @click="invoke('add')">登录并保存</button>
            <template v-if="detail.saved || detail.kind==='当前'">
              <button type="button" class="outline" @click="invoke('export')">导出账号 JSON</button>
              <button type="button" class="outline" @click="invoke('export',{sub2api:true})">导出 Sub2API JSON</button>
            </template>
            <button type="button" v-if="detail.indexed" @click="invoke('forget')">移除保存的登录</button>
            <button type="button" class="error" @click="invoke('delete')">删除卡片</button>
            <button type="button" v-if="detail.kind!=='当前'" class="error" @click="invoke('clear')">清除账号数据</button>
          </div>
          <p>导出文件包含登录凭据。清除账号数据不生成备份，无法撤销。</p>
        </details>
        <div class="actions"><button type="button" @click="dialog?.close()">取消</button><button class="primary">保存修改</button></div>
      </form>
    </template>
  </dialog>
</template>
