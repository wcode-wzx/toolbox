<script setup lang="ts">
import {computed, nextTick, onMounted, onUnmounted, ref, watch} from 'vue'
import {ClipboardList,Clock3,Copy,FileText,Link,Pause,Play,Search,Settings2,ShieldCheck,Star,Trash2,X,Keyboard,ChevronLeft,ChevronRight} from 'lucide-vue-next'
import ConfirmDialog from '../../src/ConfirmDialog.vue'
import {request,revision} from './port'

const props=defineProps<{view:'workspace'|'panel'|'widget'}>()
const panel=props.view==='panel', widget=props.view==='widget'
type Row={id:number,preview:string,link:boolean,stamp:number,starred:boolean}
type Stats={count:number,today:number,favorites:number,bytes:number,recording:boolean,until:number,error?:string,shortcutError?:boolean}
type Settings={days:number,limit:number,excluded:string[],shortcut:string}
const stats=ref<Stats>(),settings=ref<Settings>()
const tabs=[['all','全部历史',Clock3],['starred','我的收藏',Star],['text','文本',FileText],['links','链接',Link]] as const
const combos:Record<string,string>={'shift-v':'⌘ ⇧ V','option-v':'⌘ ⌥ V','option-c':'⌘ ⌥ C',off:'关闭'}
const page=ref('all'), q=ref(''), offset=ref(0), rows=ref<Row[]>([]), more=ref(false)
const selected=ref<number[]>([]), cursor=ref(0), search=ref<HTMLInputElement>(), list=ref<HTMLElement>()
const error=ref(''), note=ref(''), busy=ref(false), preview=ref(''), previewDialog=ref<HTMLDialogElement>()
const menu=ref<HTMLDialogElement>(), contextRow=ref<Row>()
function context(event:MouseEvent,row:Row){
  if(panel || !menu.value)return
  contextRow.value=row
  menu.value.style.left=Math.max(6,Math.min(event.clientX,innerWidth-164))+'px'
  menu.value.style.top=Math.max(6,Math.min(event.clientY,innerHeight-176))+'px'
  menu.value.showModal()
}
const confirm=ref(''), duration=ref(0), blacklist=ref(''), ids=ref<number[]>([])
const size=computed(()=>((stats.value?.bytes??0)/1048576).toFixed(2)+' MB')
const status=computed(()=>stats.value?.recording?'记录中':stats.value?.until?'暂停至 '+time(stats.value.until):'未记录')
const time=(n:number)=>new Date(n*1000).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit'})
function stamp(n:number){
  const d=new Date(n*1000)
  return (d.toDateString()===new Date().toDateString()?'今天':(d.getMonth()+1)+' 月 '+d.getDate()+' 日')+' '+time(n)
}
let ticket=0, timer:number, messageTimer:number
async function refresh(){
  const id=++ticket
  try{
    const summary=await request<Stats>('stats')
    if(id!==ticket)return
    stats.value=summary
    if(widget || page.value==='settings')return
    const data=await request<{items:Row[],more:boolean}>('list',{q:q.value,filter:page.value,offset:offset.value})
    if(id!==ticket)return
    if(!data.items.length && offset.value){offset.value=0;return}
    const prev=rows.value[cursor.value]?.id
    rows.value=data.items
    more.value=data.more
    cursor.value=Math.max(0,rows.value.findIndex(r=>r.id===prev))
    selected.value=selected.value.filter(id=>rows.value.some(r=>r.id===id))
  }catch(e){if(id===ticket)error.value=String(e)}
}
function schedule(wait=80){
  ticket++
  clearTimeout(timer)
  timer=window.setTimeout(refresh,wait)
}
watch(revision,()=>schedule())
watch([q,page],()=>{
  offset.value=0;cursor.value=0;selected.value=[];rows.value=[];more.value=false
  schedule(140)
})
watch(offset,()=>{list.value?.scrollTo(0,0);cursor.value=0;selected.value=[];schedule(0)})
function success(text:string){
  note.value=text
  clearTimeout(messageTimer)
  messageTimer=window.setTimeout(()=>note.value='',2200)
}
async function run(task:()=>Promise<void>){
  if(busy.value)return
  busy.value=true;error.value=''
  try{await task()}catch(e){error.value=String(e)}
  finally{busy.value=false}
}
function close(){return request('close')}
function copy(row:Row){
  run(async()=>{await request('copy',{id:row.id});if(panel)await close();else success('已复制')})
}
function show(row:Row){
  run(async()=>{preview.value=await request<string>('preview',{id:row.id});previewDialog.value?.showModal()})
}
function star(row:Row){
  run(async()=>{await request('star',{id:row.id});await refresh()})
}
function remove(items:number[]){ids.value=[...items];confirm.value='delete'}
function record(){
  if(!stats.value?.recording){confirm.value='start';return}
  run(async()=>{
    if(widget) await request('pause')
    else await request('record',{enabled:false,minutes:duration.value})
    await refresh()
  })
}
function apply(){
  const action=confirm.value
  confirm.value=''
  run(async()=>{
    if(action==='start')await request('record',{enabled:true,minutes:0})
    if(action==='delete')await request('delete',{ids:[...ids.value]})
    if(action==='clear')await request('clear')
    if(action==='save' && settings.value){
      const {days,limit}=settings.value
      await request('configure',{days,limit,excluded:blacklist.value.split(/[\s,，]+/).filter(Boolean)})
      success('偏好已保存')
    }
    selected.value=[]
    await refresh()
  })
}
function prefs(){
  run(async()=>{
    settings.value=await request<Settings>('settings')
    blacklist.value=settings.value.excluded.join('\n')
    page.value='settings'
  })
}
function shortcut(event:Event){
  const input=event.target as HTMLSelectElement
  const key=input.value
  input.value=settings.value!.shortcut
  run(async()=>{await request('shortcut',{key});settings.value!.shortcut=key;success('快捷键已更新');await refresh()})
}
async function keyboard(e:KeyboardEvent){
  if(e.isComposing || menu.value?.open || confirm.value || previewDialog.value?.open || widget)return
  if(e.key==='Escape' && panel){e.preventDefault();await close();return}
  if(page.value==='settings' || (e.target as Element)?.closest?.('select,button,input[type=checkbox]'))return
  const cmd=e.metaKey||e.ctrlKey
  if(cmd && e.key==='f'){e.preventDefault();search.value?.select();return}
  if(!rows.value.length)return
  if(cmd && /^[1-9]$/.test(e.key) && panel){
    e.preventDefault();const row=rows.value[Number(e.key)-1]; if(row)copy(row)
  }else if(['ArrowDown','ArrowUp'].includes(e.key)){
    e.preventDefault()
    cursor.value=Math.min(rows.value.length-1,Math.max(0,cursor.value+(e.key==='ArrowDown'?1:-1)))
    await nextTick()
    list.value?.querySelector('.current')?.scrollIntoView({block:'nearest'})
  }else if(e.key==='Enter'){e.preventDefault();copy(rows.value[cursor.value])}
  else if(e.key===' ' && (document.activeElement!==search.value || !q.value)){e.preventDefault();show(rows.value[cursor.value])}
}
onMounted(()=>{
  if(widget)document.body.classList.add('summary')
  window.addEventListener('keydown',keyboard)
  if(panel)search.value?.focus()
  refresh()
})
onUnmounted(()=>{window.removeEventListener('keydown',keyboard);clearTimeout(timer);clearTimeout(messageTimer)})
</script>
<template>
  <section v-if="widget" class="summary">
    <div v-if="stats" class="metrics">
      <span><b>{{stats.count}}</b>历史记录</span><span><b>{{stats.favorites}}</b>收藏</span><span><b>{{stats.today}}</b>今日</span>
      <button v-if="stats.recording" class="outline" :disabled="busy" @click="record"><Pause/>暂停</button>
    </div>
    <p :class="{error:error||stats?.error}">{{error||stats?.error||status+' · '+size}}</p>
  </section>
  <div v-else class="plugin-workspace" :class="{panel}">
    <aside v-if="!panel" class="plugin-nav">
      <div class="plugin-brand" data-id="clipboard"><span class="app-icon"><ClipboardList/></span><h3>ClipFlow</h3></div>
      <button v-for="[key,label,icon] in tabs" :key="key" :aria-current="page===key||undefined" @click="page=key">
        <component :is="icon"/>{{label}}<small v-if="key==='starred'">{{stats?.favorites}}</small>
      </button>
      <button class="separated" :aria-current="page==='settings'||undefined" @click="prefs"><Settings2/>偏好设置</button>
      <p class="privacy"><ShieldCheck/>仅保存在本机</p>
    </aside>
    <main class="plugin-page">
      <header v-if="!panel">
        <h1>{{page==='settings'?'偏好设置':'剪贴板'}}</h1>
        <div class="tools">
          <span class="status" :class="{on:stats?.recording}">{{status}}</span>
          <select v-if="stats?.recording" v-model="duration" aria-label="暂停时长">
            <option :value="0">手动恢复</option><option v-for="n in [5,30,60]" :key="n" :value="n">{{n}} 分钟</option>
          </select>
          <button :class="stats?.recording?'outline':'primary'" :disabled="busy || !stats" @click="record">
            <Pause v-if="stats?.recording"/><Play v-else/>{{stats?.recording?'暂停记录':'开启记录'}}
          </button>
        </div>
      </header>
      <p v-if="error||stats?.error||stats?.shortcutError" role="alert" class="error">{{error||stats?.error||'快捷键已被占用，请在偏好设置中更换'}}</p>
      <p v-if="note" role="status">{{note}}</p>
      <section v-if="page==='settings' && settings" class="card prefs">
        <h2><Keyboard/>快捷面板</h2>
        <div class="line"><label for="hotkey">全局快捷键</label>
          <select id="hotkey" :value="settings.shortcut" @change="shortcut" :disabled="busy">
            <option v-for="(label,key) in combos" :key="key" :value="key">{{label}}</option>
          </select>
        </div>
        <h2><ShieldCheck/>隐私与存储</h2>
        <p>跳过标记为机密的内容、常见密码管理器和部分疑似密钥。过滤无法识别所有敏感信息，复制机密前请暂停记录。</p>
        <label>排除应用（Bundle ID，每行一个）<textarea v-model="blacklist" spellcheck="false" placeholder="com.apple.Terminal"/></label>
        <div class="line">
          <label>保留天数<input type="number" min="1" max="365" v-model.number="settings.days"/></label>
          <label>最大条数<input type="number" min="10" max="5000" v-model.number="settings.limit"/></label>
        </div>
        <p>单条不超过 1 MB，加密内容总量上限 200 MB。自动清理保留收藏。</p>
        <footer><button class="primary" :disabled="busy" @click="confirm='save'">保存偏好</button></footer>
      </section>
      <template v-else>
        <div class="tools search">
          <label><Search/><input ref="search" type="search" autocomplete="off" autocorrect="off" spellcheck="false" maxlength="240" v-model="q" placeholder="搜索剪贴板历史" aria-label="搜索剪贴板历史"/>
            <kbd v-if="!panel">⌘ F</kbd></label>
          <button v-if="panel" @click="close" aria-label="关闭"><X/></button>
          <button v-else class="outline" @click="run(()=>request('show'))"><Keyboard/>快捷面板</button>
        </div>
        <nav v-if="panel"><button v-for="[key,label] in tabs" :key="key" :aria-pressed="page===key" @click="page=key;search?.focus()">{{label}}</button></nav>
        <div v-if="!rows.length" class="empty card">
          <ClipboardList/>
          <h2>{{q?'没有匹配的记录':stats?.count?'暂无此类记录':'暂无历史记录'}}</h2>
          <p>{{q?'试试其他关键词':stats?.recording?'复制文本或链接后，将在这里显示':'在剪贴板工作区开启记录后，仅保存新复制的文本和链接。'}}</p>
        </div>
        <div v-else ref="list" class="rows card" tabindex="0">
          <div v-for="(row,i) in rows" :key="row.id" class="clip" :class="{current:cursor===i}" @click="cursor=i;list?.focus({preventScroll:true})"
            @dblclick="copy(row)" @contextmenu.prevent="context($event,row)">
            <input v-if="!panel" type="checkbox" :value="row.id" v-model="selected" :aria-label="'选择第 '+(i+1)+' 条'" @click.stop/>
            <component :is="row.link?Link:FileText"/>
            <div class="entry"><div>{{row.preview}}</div><small v-if="!panel">{{stamp(row.stamp)}}</small></div>
            <template v-if="!panel">
              <button :aria-label="row.starred?'取消收藏':'收藏'" :aria-pressed="row.starred" @click.stop="star(row)" @dblclick.stop><Star/></button>
              <button aria-label="复制" @click.stop="copy(row)" @dblclick.stop><Copy/></button>
              <button aria-label="删除" @click.stop="remove([row.id])" @dblclick.stop><Trash2/></button>
            </template>
            <kbd v-else-if="i<9">⌘ {{i+1}}</kbd>
          </div>
        </div>
        <footer>
          <small v-if="panel">↑↓ 选择　↵ 复制　空格预览　Esc 关闭</small>
          <small v-else>共 {{stats?.count||0}} 条 · {{size}}</small>
          <div v-if="more||offset" class="tools">
            <button aria-label="上一页" :disabled="!offset" @click="offset-=40"><ChevronLeft/></button>
            {{offset/40+1}}
            <button aria-label="下一页" :disabled="!more" @click="offset+=40"><ChevronRight/></button>
          </div>
          <button v-if="!panel && selected.length" class="danger" @click="remove(selected)">删除所选 ({{selected.length}})</button>
          <button v-else-if="!panel" class="subtle" :disabled="!stats || stats.count===stats.favorites" @click="confirm='clear'">清理历史</button>
        </footer>
      </template>
    </main>
    <dialog ref="menu" class="row-menu" aria-label="记录操作" @click="menu?.close()">
      <template v-if="contextRow">
        <button @click="copy(contextRow)"><Copy/>复制</button>
        <button @click="show(contextRow)"><FileText/>预览内容</button>
        <button @click="star(contextRow)"><Star/>{{contextRow.starred?'取消收藏':'收藏'}}</button>
        <button class="error" @click="remove([contextRow.id])"><Trash2/>删除</button>
      </template>
    </dialog>
    <dialog ref="previewDialog" aria-label="内容预览" @close="preview=''">
      <header><h2>内容预览</h2><button aria-label="关闭预览" @click="previewDialog?.close()"><X/></button></header>
      <pre>{{preview}}</pre>
    </dialog>
    <ConfirmDialog :open="!!confirm" :title="confirm==='start'?'开启剪贴板记录？':confirm==='save'?'保存保留规则？':confirm==='clear'?'清理历史？':'删除 '+ids.length+' 条记录？'"
      :action="confirm==='start'?'确认开启':confirm==='save'?'保存':'确认删除'" :danger="!['start','save'].includes(confirm)" :disabled="busy" @cancel="confirm=''" @confirm="apply">
      <p v-if="confirm==='start'">仅在本机加密保存之后复制的文本与链接，密钥存入钥匙串。开启后可在后台持续记录。过滤可能遗漏密码或密钥，处理敏感内容时请暂停记录。</p>
      <p v-else-if="confirm==='save'">会立即清理超出期限或数量限制的非收藏记录，无法撤销。</p>
      <p v-else>{{confirm==='clear'?'删除所有未收藏记录，保留收藏。':'删除选中记录，包含选中的收藏。'}}无法撤销，不会修改系统剪贴板。</p>
    </ConfirmDialog>
  </div>
</template>
