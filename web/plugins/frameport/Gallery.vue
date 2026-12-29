<script setup lang="ts">
import {useSleeping} from '../../src/activity'
const sleeping = useSleeping()
import {computed, nextTick, onBeforeUnmount, onMounted, ref, shallowReactive, shallowRef, watch} from 'vue'
import {Check, Heart, Star, CircleX, Search, FolderOpen, RefreshCw, ZoomIn, Grid2X2, Image, Download, Send, Trash2, Shield, Keyboard, X, Images} from 'lucide-vue-next'
import {action, bytes} from './api'
import {formats, identity, reviewKey, transferFiles, type Mark, type Picture} from './photos'
import type {Session} from './session'
import ConfirmDialog from '../../src/ConfirmDialog.vue'
import Preview from './Preview.vue'

const {c}=defineProps<{c:Session}>()
const query=ref(''), type=ref(''), filter=ref('all'), day=ref('')
const filters = [
  {id:'all', name:'全部', icon:Images}, {id:'pick', name:'喜欢', icon:Heart},
  {id:'star', name:'星标', icon:Star}, {id:'reject', name:'废片', icon:CircleX},
]
const output=ref(localStorage.getItem('frameport.output') || '')
if (!formats.includes(output.value)) output.value=''
const density=ref(Math.min(320,Math.max(144,Number(localStorage.getItem('frameport.density')) || 209)))
watch(output,v=>localStorage.setItem('frameport.output',v))
watch(density,v=>localStorage.setItem('frameport.density',String(v)))
const reviewStore='frameport.review.'+(c.status?.demo?'demo':c.local?'local':c.info?.source || 'camera')
const marks=ref<Record<string,Mark>>({})
try { marks.value=JSON.parse(localStorage.getItem(reviewStore) || '{}') || {} } catch { c.error='读取选片标记失败' }
const mark=(p:Picture):Mark=>marks.value[reviewKey(p)] || {}
function rate(p:Picture,value:number|'pick'|'reject') {
  const key=reviewKey(p)
  const m={...mark(p)}
  if (typeof value==='number') m.star=value || undefined
  else m.flag=m.flag===value ? undefined : value
  const previous=marks.value[key]
  if (m.star || m.flag) marks.value[key]=m
  else delete marks.value[key]
  try { localStorage.setItem(reviewStore,JSON.stringify(marks.value)) }
  catch {
    if (previous) marks.value[key]=previous
    else delete marks.value[key]
    c.error='选片标记保存失败，请检查可用空间后重试。'
  }
}
const pictures=computed(()=>c.pictures)
const days=computed(()=>[...new Set(pictures.value.map(p=>p.taken.slice(0,10)))])
const matches=computed(()=>{
  const term=query.value.trim().toLowerCase()
  return pictures.value.filter(p=>
    (!term || p.parts.some(f=>(f.name+' '+f.taken).toLowerCase().includes(term))) &&
    (!day.value || p.taken.startsWith(day.value)) &&
    (!type.value || p.types.includes(type.value)) &&
    (filter.value==='all' || filter.value===mark(p).flag || filter.value==='star' && mark(p).star ||
     filter.value==='review' && p.parts.some(f=>c.review.has(f.id))))
})
const chosen=(p:Picture)=>c.selection.has(identity(p))
const selected=computed(()=>pictures.value.filter(chosen))
const likes=computed(()=>matches.value.filter(p=>mark(p).flag==='pick'))
const files=computed(()=>transferFiles(selected.value,output.value))
const current=ref('')
const position=computed(()=>matches.value.findIndex(p=>identity(p)===current.value))
const preview= computed(()=>matches.value[position.value])
const strip=computed(()=>matches.value.slice(Math.max(0,position.value-5),position.value+6))
const targets=computed(()=>preview.value && !selected.value.length ? [preview.value] : selected.value)
const count=computed(()=>transferFiles(targets.value,output.value).length)
const likeCount=computed(()=>transferFiles(likes.value,output.value).length)
const shortcuts=ref<HTMLDialogElement>()
const deleting=shallowRef<Picture[]>([])
const deleteFiles=computed(()=>transferFiles(deleting.value))
const locked=computed(()=>!!c.busy || c.transferring)
let anchor=''
function toggle(p:Picture,range=false) {
  const key=identity(p)
  const start=matches.value.findIndex(f=>identity(f)===anchor), end=matches.value.indexOf(p)
  if (range && start>=0 && end>=0) {
    for (const f of matches.value.slice(Math.min(start,end),Math.max(start,end)+1)) c.selection.add(identity(f))
  } else if (chosen(p)) c.selection.delete(key)
  else c.selection.add(key)
  anchor=key
}
function selectAll() {
  for (const p of matches.value) c.selection.add(identity(p))
}
function show(p?:Picture) {
  if (!p || c.transferring) return
  current.value=identity(p)
  anchor=current.value
}
function enqueue(send:boolean, favorites=false) {
  if (locked.value) return
  const ids=transferFiles(favorites ? likes.value : targets.value,output.value).map(f=>f.id)
  if (!ids.length) return
  current.value=''
  c.enqueue(ids,send)
}
// Download filters never limit a camera deletion. Sony removes the whole group.
const hiddenCount=computed(()=>selected.value.length ? selected.value.length-matches.value.filter(chosen).length : 0)
const deleteTargets=computed(()=>preview.value ? [preview.value] : selected.value)
const deleteBlock=computed(()=>{
  if (!c.info?.canDelete) return '机身不支持无线删除'
  if (!preview.value && hiddenCount.value) return '请取消选择或清除筛选后再删除'
  if (deleteTargets.value.some(p=>p.protected)) return '包含受保护照片'
  return ''
})
const cannotDelete=computed(()=>c.local || !c.active || locked.value || !!c.status?.busy ||
  !!deleteBlock.value || !deleteTargets.value.length)
function askDelete() {
  if (!cannotDelete.value) deleting.value=deleteTargets.value
}
// Dismiss a stale confirmation on refresh, camera change or workspace switch.
watch([deleteTargets,()=>c.info?.source,()=>c.active],()=>{deleting.value=[]})
function remove() {
  if (cannotDelete.value || deleting.value!==deleteTargets.value) return
  const ids=deleteFiles.value.map(f=>f.id)
  deleting.value=[]
  current.value=''
  c.command('delete',{confirmed:true,ids})
}

// Virtual rows keep DOM size bounded. Load thumbnails serially so card I/O can
// yield to selections, captures and high resolution previews.
const grid=ref<HTMLElement>()
const width=ref(800), height=ref(460), scroll=ref(0)
const columns=computed(()=>Math.max(2,Math.floor((width.value+14)/(density.value+14))))
const row=computed(()=>Math.round(((width.value+14)/columns.value-14)*2/3)+73)
const first=computed(()=>Math.max(0,Math.floor(scroll.value/row.value)-1))
const total=computed(()=>Math.ceil(matches.value.length/columns.value)*row.value)
const visible=computed(()=>matches.value.slice(first.value*columns.value,(first.value+Math.ceil(height.value/row.value)+2)*columns.value))
function onScroll() {
  scroll.value=grid.value?.scrollTop || 0
  if (c.active && !locked.value && c.remaining && scroll.value+height.value>total.value-100) c.reload(true)
}
const observer=new ResizeObserver(([entry])=>{
  if (!entry.contentRect.width) return
  width.value=entry.contentRect.width
  height.value=entry.contentRect.height
})
onMounted(()=>observer.observe(grid.value!))
onBeforeUnmount(()=>observer.disconnect())
watch([query,day,filter,type,density],()=>{
  scroll.value=0
  grid.value?.scrollTo(0,0)
})
const thumbs=shallowReactive(new Map<string,string>())
watch(sleeping, asleep => { if (asleep) thumbs.clear() })
const thumb=(p:Picture)=>thumbs.get(identity(p))
const wanted=computed(()=>preview.value ? strip.value : visible.value)
let fetching=false, disposed=false
onBeforeUnmount(()=>{disposed=true})
async function loadImages() {
  if (fetching || disposed) return
  fetching=true
  try {
    while (!disposed && c.active && !locked.value) {
      const next=wanted.value.find(p=>!thumbs.has(identity(p)))
      if (!next) break
      const key=identity(next)
      let image = ''
      try { image = await action<string>('thumb',{id:next.id,local:c.local}) }
      catch { /* Keep a placeholder for failed thumbnails. */ }
      if (disposed || sleeping.value) return
      thumbs.set(key,image)
      if (thumbs.size>150) {
        const keep=new Set(wanted.value.map(identity))
        for (const id of thumbs.keys()) if (!keep.has(id)) { thumbs.delete(id); break }
      }
    }
  } finally { fetching=false }
}
watch([wanted,()=>c.active,locked],loadImages,{immediate:true})
function reload() {
  for (const [k,v] of thumbs) if (!v) thumbs.delete(k)
  c.reload()
}
function keydown(e:KeyboardEvent) {
  if (!c.active || document.querySelector('dialog[open]') || e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return
  const key=e.key.toLowerCase(), cmd=e.metaKey || e.ctrlKey
  const p=preview.value || matches.value.find(f=>identity(f)===anchor) || matches.value[0]
  if (cmd && key==='a') selectAll()
  else if (cmd && key==='enter') enqueue(true,e.shiftKey)
  else if (cmd || e.altKey || !p) return
  else if (key===' ') preview.value ? current.value='' : show(p)
  else if (key==='arrowright' || key==='arrowleft') show(matches.value[matches.value.indexOf(p)+(key==='arrowright'?1:-1)])
  else if (key==='p' || key==='x') rate(p,key==='p'?'pick':'reject')
  else if (/^[0-5]$/.test(key)) rate(p,Number(key))
  else return
  e.preventDefault()
}
watch(()=>c.active,(on,_,cleanup)=>{
  if (!on) return
  window.addEventListener('keydown',keydown)
  cleanup(()=>window.removeEventListener('keydown',keydown))
},{immediate:true})
watch(preview,(p,old)=>{
  if (p || !old) return
  current.value=''
  const i=matches.value.findIndex(f=>identity(f)===anchor)
  if (i<0) return
  const y=Math.floor(i/columns.value)*row.value
  if (y<scroll.value || y+row.value>scroll.value+height.value) nextTick(()=>grid.value?.scrollTo(0,y))
})
</script>

<template>
  <div class="fp-gallery">
    <header><h1>{{c.local?'本地图库':'相机照片'}} <small>{{matches.length}} 张</small></h1>
      <div class="tools">
        <button title="快捷键" @click="shortcuts?.showModal()"><Keyboard/></button>
        <button class="outline" v-if="c.local" @click="c.command('reveal')"><FolderOpen/>打开保存目录</button>
        <button class="outline" :disabled="locked" @click="reload"><RefreshCw/>刷新</button>
      </div>
    </header>
    <div class="fp-filters">
      <div class="segmented">
        <button v-for="f in filters" :key="f.id" :aria-pressed="filter===f.id" @click="filter=f.id"><component :is="f.icon"/>{{f.name}}</button>
        <button v-if="!c.local && (c.review.size || filter==='review')" :aria-pressed="filter==='review'" @click="filter='review'">待核对</button>
      </div>
      <label class="fp-search"><Search/><input type="search" v-model="query" placeholder="文件名或日期" aria-label="搜索照片"></label>
      <select v-if="days.length>1 || day" v-model="day" aria-label="拍摄日期"><option value="">全部日期</option><option v-for="date in days" :key="date">{{date}}</option></select>
      <select v-model="type" aria-label="筛选格式"><option value="">全部格式</option><option v-for="f in formats" :key="f">{{f}}</option></select>
      <label class="fp-density" :class="{compact:days.length>1}"><Grid2X2/><input type="range" aria-label="缩略图大小" min="144" max="320" v-model.number="density"></label>
    </div>
    <div class="fp-grid" ref="grid" @scroll="onScroll">
      <div v-if="matches.length" :style="{height:total+'px',paddingTop:first*row+'px',gridTemplateColumns:'repeat('+columns+', minmax(0,1fr))'}" class="fp-tiles">
        <article v-for="p in sleeping ? [] : visible" :key="identity(p)" :class="['fp-tile',{chosen:chosen(p)}]" :style="{height:row-14+'px'}">
          <button class="fp-photo" :aria-label="p.name" :aria-pressed="chosen(p)" @click="$event.detail<2 && toggle(p,$event.shiftKey)" @dblclick="show(p)">
            <span class="fp-art">
              <img v-if="thumb(p)" :src="thumb(p)" alt=""><Image v-else/>
              <i><Check v-if="chosen(p)"/></i>
              <span v-if="p.protected || mark(p).flag || mark(p).star" class="fp-flags">
                <Shield v-if="p.protected"/><Heart v-if="mark(p).flag==='pick'"/><CircleX v-if="mark(p).flag==='reject'"/>
                <template v-if="mark(p).star"><Star/>{{mark(p).star}}</template>
              </span>
            </span>
            <span class="fp-caption"><strong>{{p.name}}</strong><span>{{p.types.join(' + ')}}</span></span>
            <span class="fp-caption">{{p.taken.slice(0,16)}}<span>{{bytes(p.size)}}</span></span>
          </button>
          <button class="fp-open" :aria-label="'预览 '+p.name" :disabled="c.transferring" @click="show(p)"><ZoomIn/></button>
        </article>
      </div>
      <div v-else class="empty"><Images/><h3>{{c.busy || (pictures.length?'没有符合条件的照片':'暂无照片')}}</h3>
        <p v-if="!c.busy && c.local && !pictures.length">从相机下载的照片会按拍摄日期保存在这里。</p>
        <button v-if="!c.busy && c.local && !pictures.length" class="outline" @click="c.go('card')">{{c.info?'浏览相机照片':'连接相机'}}</button>
      </div>
      <button class="fp-more" v-if="c.remaining" :disabled="locked" @click="c.reload(true)">继续读取 · 剩余 {{c.remaining}} 个条目</button>
    </div>
    <footer class="fp-tray">
      <div class="tools">
        <button @click="selectAll" :disabled="!matches.length">全选已加载</button>
        <button v-if="selected.length" @click="c.selection.clear()">取消选择</button>
        <span>已选 {{selected.length}} 张<span v-if="selected.length"> · 传输 {{files.length}} 个文件 · {{bytes(files.reduce((s,f)=>s+f.size,0))}}</span></span>
      </div>
      <div class="tools">
        <button v-if="!c.local" class="error" :title="deleteBlock || '删除相机照片'"
          :disabled="cannotDelete || !!preview" @click="askDelete"><Trash2/>删除所选</button>
        <select v-model="output" aria-label="传输格式"><option value="">全部文件</option><option v-for="f in formats" :value="f" :key="f">仅 {{f}}</option></select>
        <button class="outline" v-if="!c.local" :disabled="locked || !files.length" @click="enqueue(false)"><Download/>下载</button>
        <button class="primary" :disabled="locked || !files.length" @click="enqueue(true)"><Send/>导入像素蛋糕</button>
      </div>
      <p v-if="!c.local && hiddenCount" class="fp-hidden-selection">有 {{hiddenCount}} 张已选照片不在当前筛选结果中。请取消选择或清除筛选后再删除。</p>
    </footer>
    <ConfirmDialog :open="!!deleting.length" :title="'从相机永久删除 '+deleting.length+' 张照片？'"
      action="确认永久删除" danger :disabled="cannotDelete" @cancel="deleting=[]" @confirm="remove">
      <p>共 {{deleteFiles.length}} 个文件 · {{bytes(deleteFiles.reduce((sum,f)=>sum+f.size,0))}}。不会删除 Mac 上的副本。</p>
      <p v-if="deleteFiles.length>deleting.length" class="error">RAW 和配对照片会一起删除，不受传输格式限制。</p>
      <ul><li v-for="f in deleteFiles" :key="f.id">{{f.name}} · {{bytes(f.size)}} · {{f.taken}}</li></ul>
      <p>请确认已备份。此操作无法撤销。</p>
    </ConfirmDialog>
    <dialog ref="shortcuts"><header><h2>选片快捷键</h2><button @click="shortcuts?.close()"><X/></button></header>
      <div v-for="(v,k) in {'空格 / Esc':'切换预览 / 退出','← / → / F':'切换照片 / 全屏','P / X':'喜欢 / 废片（再次按下取消）','1 – 5 / 0':'评分 / 清除评分','Shift + 单击':'连续选择','⌘ A':'全选已加载的筛选结果','⌘ Enter':'导入所选或当前预览','⌘ Shift Enter':'导入筛选结果中喜欢的照片'}" :key="k" class="line"><strong>{{k}}</strong>{{v}}</div>
    </dialog>
    <Preview v-if="preview" :photo="preview" :c="c" :next="matches[position+1]" :position="position" :total="matches.length"
      :mark="mark(preview)" :selected="chosen(preview)" :count="count" :likes="likeCount" :thumb="thumb(preview)"
      :cannot-delete="cannotDelete" :delete-block="deleteBlock" @request-delete="askDelete"
      @close="current=''" @move="show(matches[position+$event])" @rate="rate(preview,$event)" @toggle="toggle(preview)" @transfer="enqueue">
      <button v-for="f in strip" :key="f.id" :aria-pressed="preview.id===f.id" :aria-label="f.name" @click="show(f)">
        <img v-if="thumb(f)" :src="thumb(f)" alt=""><Image v-else/>
      </button>
    </Preview>
  </div>
</template>
