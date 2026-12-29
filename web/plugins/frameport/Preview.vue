<script setup lang="ts">
import {ref, watch} from 'vue'
import {Check, ChevronLeft, ChevronRight, CircleX, Download, Heart, Maximize, Minimize, Star, Trash2, X} from 'lucide-vue-next'
import {action, bytes, invoke} from './api'
import {identity, type Mark, type Picture} from './photos'
import type {Session} from './session'
const props=defineProps<{photo:Picture; c:Session; next?:Picture; position:number; total:number; mark:Mark;
  selected:boolean; count:number; likes:number; thumb?:string; cannotDelete:boolean; deleteBlock:string}>()
const emit=defineEmits<{close:[]; move:[number]; rate:[number|'pick'|'reject']; toggle:[]; transfer:[boolean,boolean?]; requestDelete:[]}>()
const full=ref(false), zoom=ref(false), image=ref(''), error=ref(''), size=ref('')
const viewport=ref<HTMLElement>()
function fullscreen(enabled:boolean) {
  full.value=enabled
  invoke('fullscreen',{enabled}).catch(e=>{ full.value=false; error.value=String(e) })
}
function key(e:KeyboardEvent) {
  if (e.ctrlKey || e.metaKey || e.altKey || document.querySelector('dialog[open]')) return
  if (e.key==='Escape') full.value ? fullscreen(false) : emit('close')
  else if (e.key.toLowerCase()==='f') fullscreen(!full.value)
  else return
  e.preventDefault()
}
watch(()=>props.c.active,(on,_,cleanup)=>{
  if (!on) return
  window.addEventListener('keydown',key)
  cleanup(()=>{
    window.removeEventListener('keydown',key)
    if (full.value) fullscreen(false)
  })
},{immediate:true})
watch([()=>identity(props.photo),()=>props.c.active],([,active],_,cleanup)=>{
  let cancelled=false
  let prefetch:number
  image.value=size.value=error.value=''
  zoom.value=false
  if (!active) return
  const timer=window.setTimeout(async()=>{
    try {
      const src=await action<string>('thumb',{id:props.photo.id,local:props.c.local,large:true})
      if (cancelled) return
      image.value=src
      prefetch=window.setTimeout(()=>{
        const {c,next}=props
        if (next && !c.local && c.preload && !c.busy && !c.status?.busy && !c.transferring)
          action('prefetch',{id:next.id}).catch(()=>{})
      },650)
    } catch(e) { if (!cancelled) error.value=String(e) }
  },130)
  cleanup(()=>{cancelled=true;clearTimeout(timer);clearTimeout(prefetch)})
},{immediate:true})
function loaded(e:Event) {
  const img=e.target as HTMLImageElement
  if (image.value && img.isConnected && img.dataset.quality==="original") size.value=img.naturalWidth+' × '+img.naturalHeight
}
function toggleZoom() {
  if (!size.value) return
  zoom.value=!zoom.value
  requestAnimationFrame(()=>{
    const box=viewport.value
    if (box) box.scrollTo((box.scrollWidth-box.clientWidth)/2,(box.scrollHeight-box.clientHeight)/2)
  })
}
</script>
<template>
  <div class="fp-preview" role="dialog" aria-label="照片预览">
    <header>
      <div class="tools"><button title="退出预览" @click="emit('close')"><X/></button><strong>{{photo.name}}</strong><span>{{position+1}} / {{total}}</span></div>
      <span>{{photo.taken}} · {{photo.types.join(' + ')}} · {{bytes(photo.size)}}</span>
      <div class="tools"><span>{{size || (error?'':'正在读取高清预览…')}}</span>
        <button v-if="!c.local" class="fp-delete-current" :disabled="cannotDelete" :title="deleteBlock || '从相机删除当前照片'"
          @click="emit('requestDelete')"><Trash2/>删除当前照片</button>
        <button :disabled="!size" @click="toggleZoom">{{zoom?'适应窗口':'100%'}}</button>
        <button title="切换全屏" @click="fullscreen(!full)"><Minimize v-if="full"/><Maximize v-else/></button>
      </div>
    </header>
    <div class="fp-view">
      <button title="上一张" :disabled="!position" @click="emit('move',-1)"><ChevronLeft/></button>
      <div ref="viewport" :class="{zoom}">
        <img v-if="image || thumb" :key="photo.id + (image ? 'large' : 'thumb')" :data-quality="image ? 'original' : 'small'" :src="image || thumb" @load="loaded" alt="" @click="toggleZoom">
      </div>
      <button title="下一张" :disabled="!next" @click="emit('move',1)"><ChevronRight/></button>
    </div>
    <div v-if="error" class="fp-image-error">{{error}}</div>
    <div class="fp-strip"><slot/></div>
    <footer>
      <div class="tools">
        <button :aria-pressed="selected" @click="emit('toggle')"><Check/>{{selected?'已选择':'选择'}}</button>
        <button :aria-pressed="mark.flag==='pick'" @click="emit('rate','pick')"><Heart/>喜欢</button>
        <button :aria-pressed="mark.flag==='reject'" @click="emit('rate','reject')"><CircleX/>废片</button>
        <div class="fp-stars">
          <button v-for="i in 5" :key="i" :title="i+' 星'" :aria-pressed="(mark.star || 0)>=i" @click="emit('rate',i===mark.star?0:i)"><Star/></button>
        </div>
      </div>
      <div class="tools">
        <button :disabled="!likes || !!c.busy" @click="emit('transfer',true,true)">导入喜欢 ({{likes}})</button>
        <button v-if="!c.local" :disabled="!count || !!c.busy" @click="emit('transfer',false)"><Download/>下载 ({{count}})</button>
        <button class="primary" :disabled="!count || !!c.busy" @click="emit('transfer',true)">导入像素蛋糕 ({{count}})</button>
      </div>
    </footer>
  </div>
</template>
