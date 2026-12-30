<script setup lang="ts">
import {computed,nextTick,onMounted,onUnmounted,ref,watch} from 'vue'
import {ChevronLeft,ChevronRight,Clock3,CornerDownLeft,FileText,GripHorizontal,Link,Search,Settings2,Star,Terminal,Type,X} from 'lucide-vue-next'
import {usePanelHistory,type Row} from './history'
import {request} from './port'

type Appearance={transparency:number,position:'center'|'cursor'|'remember'}
const props=defineProps<{appearance?:Appearance}>()
const native=!!props.appearance
const prefs=ref<Appearance>({...(props.appearance ?? {transparency:0,position:'center'})})
const search=ref<HTMLInputElement>(),list=ref<HTMLElement>(),slider=ref<HTMLInputElement>()
const settings=ref(false),expanded=ref(false),busy=ref(false),saving=ref(false)
const message=ref('')
const {rows,query,filter,offset,more,cursor,current,loading,error,text,previewError,reading,
  refresh,page,pageNumber,truncated,fullText}=usePanelHistory(expanded)
const tabs=[['all','最近',Clock3],['starred','收藏',Star],['text','文本',Type],['links','链接',Link]] as const
const opened=Date.now()
function when(stamp:number){
  const age=Math.floor((opened/1000-stamp)/60)
  if(age<1)return '刚刚'
  if(age<60)return age+' 分钟前'
  if(age<1440)return Math.floor(age/60)+' 小时前'
  return new Date(stamp*1000).toLocaleDateString('zh-CN',{month:'short',day:'numeric'})
}
function kind(row:Row):keyof typeof types{
  if(row.link)return 'url'
  if(/^#(?:[a-f\d]{3}|[a-f\d]{6})$/i.test(row.preview))return 'color'
  if(/^(?:git|npm|pnpm|yarn|cargo|brew|docker|python3?|cd|ls)\s/.test(row.preview))return 'command'
  return 'text'
}
const types={url:'链接',color:'色值',command:'命令',text:'文本'}
const entries=computed(()=>rows.value.map(row=>{
  const lines=row.preview.trim().split(/\r?\n/)
  const needle=query.value.toLowerCase()
  const title=lines.find(line=>line.toLowerCase().includes(needle)) || lines[0] || '…'
  return {...row,type:kind(row),time:when(row.stamp),title}
}))
const selected=computed(()=>entries.value[cursor.value])
const heading=computed(()=>{
  if(selected.value?.type!=='text')return ''
  const end=text.value.indexOf('\n')
  return end>0 && end<=36 ? text.value.slice(0,end) : ''
})
const length=computed(()=>{
  let n=0
  for(const _ of text.value)n++
  return n
})
let saved={...prefs.value}
let pending:Appearance|undefined
async function save(){
  pending={...prefs.value}
  if(saving.value)return
  saving.value=true
  message.value=''
  try{
    while(pending){
      const value=pending
      pending=undefined
      if(value.transparency===saved.transparency && value.position===saved.position)continue
      await request('panelAppearance',{appearance:value})
      saved=value
    }
  }catch(e){pending=undefined;prefs.value={...saved};message.value=String(e)}
  finally{saving.value=false}
}
function restoreDefaults(){
  prefs.value={transparency:16,position:'center'}
  void save()
}
function focus(){search.value?.focus({preventScroll:true})}
function settingsBlur(e:FocusEvent){
  if(e.relatedTarget && !(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node))settings.value=false
}
async function appearance(show:boolean){
  settings.value=show
  await nextTick()
  if(show)slider.value?.focus()
  else focus()
}
function select(i:number){
  cursor.value=Math.max(0,Math.min(rows.value.length-1,i))
  focus()
}
function changeFilter(value:string){
  filter.value=value
  focus()
}
function clear(){
  query.value=''
  focus()
}
function changePage(step:number){
  page(step)
  focus()
}
function drag(){
  if(native)request('panelDrag').catch(e=>message.value=String(e))
}
let resizing=false,wide=false
async function toggle(){
  if(!expanded.value && !current.value)return
  expanded.value=!expanded.value
  focus()
  if(!native || resizing)return
  resizing=true
  try{
    // Coalesce repeated space presses while the native window is resizing.
    while(wide!==expanded.value){
      const target=expanded.value
      await request('panelLayout',{expanded:target})
      wide=target
    }
  }catch(e){message.value=String(e)}
  finally{resizing=false}
}
async function finish(row?:Row){
  if(busy.value)return
  busy.value=true
  message.value=''
  try{
    if(row)await request('copy',{id:row.id})
    await request('close')
  }catch(e){
    busy.value=false
    message.value=String(e)
    focus()
  }
}
function copy(row?:Row){if(row && !loading.value)void finish(row)}
function keyboard(e:KeyboardEvent){
  if(e.isComposing || e.keyCode===229 || busy.value || e.defaultPrevented)return
  const key=e.key
  if(key==='Escape'){
    e.preventDefault()
    if(e.repeat)return
    if(settings.value)void appearance(false)
    else if(expanded.value)void toggle()
    else if(query.value)clear()
    else void finish()
    return
  }
  if(settings.value)return
  if(e.metaKey || e.ctrlKey){
    if(key==='f'){e.preventDefault();search.value?.select()}
    else if(/^[1-9]$/.test(key)){e.preventDefault();copy(rows.value[Number(key)-1])}
    return
  }
  if(e.altKey || (e.target as Element)?.closest?.('button,select,input[type=range]'))return
  if(key==='ArrowDown'||key==='ArrowUp'){
    e.preventDefault()
    select(cursor.value+(key==='ArrowDown'?1:-1))
  }else if(key==='PageDown'||key==='PageUp'){
    e.preventDefault()
    changePage(key==='PageDown'?1:-1)
  }else if((key===' ' && (!query.value || e.target!==search.value)) || (key==='Enter' && e.shiftKey)){
    e.preventDefault()
    if(!e.repeat)void toggle()
  }else if(key==='Enter'){
    e.preventDefault()
    if(!e.repeat)copy(current.value)
  }
}
watch([cursor,rows],()=>{
  list.value?.querySelector('.current')?.scrollIntoView({block:'nearest'})
},{flush:'post'})
onMounted(()=>{
  window.addEventListener('keydown',keyboard)
  focus()
  refresh()
})
onUnmounted(()=>window.removeEventListener('keydown',keyboard))
</script>

<template>
  <section class="quick" :class="{expanded,native}" :style="{'--fill':1-prefs.transparency/100}" aria-label="ClipFlow 快捷面板">
    <div class="quick-search">
      <Search/>
      <input ref="search" v-model="query" type="text" maxlength="240" autocomplete="off" autocorrect="off" spellcheck="false"
        aria-label="搜索剪贴板历史" placeholder="搜索剪贴板历史" role="combobox" aria-controls="history" :aria-expanded="!!rows.length"
        :aria-activedescendant="current?'row-'+current.id:undefined"/>
      <button v-if="query" aria-label="清空搜索" @click="clear"><X/></button>
      <span v-if="native" class="grip" title="拖动面板" @mousedown.left.prevent="drag"><GripHorizontal/></span>
      <button class="settings" aria-label="外观设置" title="外观设置" :aria-expanded="settings" @click="appearance(!settings)"><Settings2/></button>
      <button class="dismiss" aria-label="关闭面板" title="关闭面板" @click="finish()">esc</button>
    </div>
    <nav aria-label="筛选历史">
      <button v-for="[key,label,icon] in tabs" :key="key" :aria-pressed="filter===key" @click="changeFilter(key)">
        <component :is="icon"/>{{label}}
      </button>
    </nav>
    <div class="quick-main">
      <div id="history" ref="list" role="listbox" aria-label="历史记录" :aria-busy="loading">
        <div v-for="(row,i) in entries" :key="row.id" :id="'row-'+row.id" class="clip" :class="{current:cursor===i}"
          role="option" :aria-selected="cursor===i" @mousedown.left.prevent @click="select(i)" @dblclick="copy(row)">
          <span class="glyph" :class="row.type">
            <i v-if="row.type==='color'" :style="{backgroundColor:row.preview}"/>
            <Link v-else-if="row.link"/><Terminal v-else-if="row.type==='command'"/><FileText v-else/>
          </span>
          <span class="summary-line"><span>{{row.title}}</span><Star v-if="row.starred" class="favorite" aria-label="已收藏"/></span>
          <time>{{row.time}}</time><kbd v-if="i<9">⌘ {{i+1}}</kbd>
        </div>
      </div>
      <div v-if="!rows.length" class="quick-empty" role="status">
        <template v-if="loading">正在加载…</template>
        <template v-else-if="error">{{error}}<button class="outline" @click="refresh()">重试</button></template>
        <template v-else-if="query||filter!=='all'">没有匹配的记录<button @click="clear();changeFilter('all')">查看全部历史</button></template>
        <template v-else>暂无历史记录<p>请在剪贴板工作区开启记录后复制文本或链接。</p></template>
      </div>
      <aside v-if="expanded && selected" aria-label="内容预览" :aria-busy="reading">
        <div class="detail-meta">
          <span class="glyph" :class="selected.type">
            <i v-if="selected.type==='color'" :style="{backgroundColor:selected.preview}"/>
            <Link v-else-if="selected.link"/><Terminal v-else-if="selected.type==='command'"/><FileText v-else/>
          </span>
          {{types[selected.type]}}<Star v-if="selected.starred" class="favorite"/><time>{{selected.time}}</time>
        </div>
        <p v-if="reading">正在加载…</p>
        <p v-else-if="previewError" role="alert">{{previewError}}</p>
        <template v-else>
          <pre :key="selected.id" dir="auto" :class="selected.type"><strong v-if="heading">{{heading}}</strong>{{text.slice(heading.length)}}</pre>
          <small v-if="truncated" class="partial">复制时保留全文<button @click="fullText();focus()">查看全文</button></small>
          <small v-else>{{length}} 字符</small>
        </template>
      </aside>
    </div>
    <footer>
      <div v-if="more||offset" class="paging">
        <button aria-label="上一页" :disabled="!offset||loading" @click="changePage(-1)"><ChevronLeft/></button>
        {{pageNumber}}
        <button aria-label="下一页" :disabled="!more||loading" @click="changePage(1)"><ChevronRight/></button>
      </div>
      <small v-else class="hint">↑ ↓　选择</small>
      <button class="peek" :disabled="!current&&!expanded" :aria-expanded="expanded" @click="toggle">
        <kbd>{{query?'⇧ ↵':'空格'}}</kbd>{{expanded?'收起':'预览'}}
      </button>
      <button class="primary" :disabled="busy||!current" @click="copy(current)">复制<CornerDownLeft/></button>
    </footer>
    <div v-if="settings" class="shield" @click.self="appearance(false)">
      <section role="dialog" aria-label="外观设置" class="appearance" @focusout="settingsBlur">
        <header><strong>外观设置</strong><button aria-label="关闭外观设置" @click="appearance(false)"><X/></button></header>
        <template v-if="native">
          <label for="transparency">背景透明度 <output>{{prefs.transparency}}%</output></label>
          <input id="transparency" ref="slider" type="range" min="0" max="45" step="1" v-model.number="prefs.transparency"
            :aria-valuetext="prefs.transparency+'%'" @change="save"/>
          <label>打开位置
            <select v-model="prefs.position" @change="save">
              <option value="center">屏幕居中</option><option value="cursor">鼠标附近</option><option value="remember">记住位置</option>
            </select>
          </label>
          <button class="reset" :disabled="saving" @click="restoreDefaults">恢复默认</button>
        </template>
        <p v-else>更新 Toolbox 主程序后，可设置面板透明度和打开位置。</p>
      </section>
    </div>
    <div v-if="message" class="notice" role="alert" @click="message=''">{{message}}<button aria-label="关闭提示"><X/></button></div>
  </section>
</template>

<style src="./panel.css"></style>
