<script setup lang="ts">
import {computed,ref,watch} from 'vue'
import {FolderOpen,Plus,SquareTerminal,Camera,Undo2,ArrowDownToLine,CheckCircle2,ShieldAlert,HardDrive,Trash2} from 'lucide-vue-next'
import {action,short,type Model} from './api'
import type {Session} from './session'
const {s,m}=defineProps<{s:Session;m:Model}>()
const tabs=[{id:'list',title:'工作区列表'},{id:'restore',title:'快照与恢复'},{id:'history',title:'操作历史'},{id:'diagnostics',title:'状态诊断'}] as const
const statuses={Add:'可新增',Shared:'已存在',Keep:'原有保留',Missing:'目录缺失',NoAccess:'无权限',Unsupported:'不可用'}
const phases={Prepared:'已备份',JsonWritten:'已写入 JSON',Complete:'已完成',RolledBack:'已回滚'}
const home=ref(m.workspace.codex_home),sqlite=ref(m.workspace.sqlite_home)
const name=ref(m.workspace.name),snapshot=ref('')
const choice=ref(0),selected=ref<string[]>([])
const source=computed(()=>m.sources[choice.value])
const available=computed(()=>source.value?.rows.filter(r=>r.status==='Add').map(r=>r.path) || [])
const changed=computed(()=>home.value!==m.workspace.codex_home || sqlite.value!==m.workspace.sqlite_home)
const lock=computed(()=>!!s.busy || m.demo)
watch([choice,()=>m.revision],()=>{selected.value=[];if(choice.value>=m.sources.length) choice.value=0})
async function pick(local:boolean){
  try{
    const path=await action<string|null>('pick',s.payload({kind:'folder'}))
    if (path) {
      if(local)sqlite.value=path
      else {if (sqlite.value===home.value)sqlite.value=path;home.value=path}
    }
  }catch(e){s.error=String(e)}
}
async function save(){
  if(await s.run('snapshot',{name:snapshot.value})){snapshot.value='';choice.value=0}
}
async function restore(){
  if(await s.run('restore',{index:choice.value,selected:[...selected.value]}))s.tab='history'
}
</script>
<template>
  <div class="cx-tabs">
    <button v-for="t in tabs" :key="t.id" :aria-pressed="s.tab===t.id" @click="s.tab=t.id">{{t.title}}</button>
  </div>
  <template v-if="s.tab==='list'">
    <div class="cx-panel">
      <header><h2><HardDrive/>{{m.workspace.name}}</h2><button class="outline" :disabled="lock" @click="s.run('launch')"><SquareTerminal/>启动 Codex</button></header>
      <p>当前账号 {{m.owner || '待核对'}} · {{m.roots.length}} 个目录</p>
      <form @submit.prevent="s.run('paths',{home,sqlite})">
        <label>共享目录 CODEX_HOME
          <span class="tools"><input v-model="home" required :disabled="lock"><button type="button" class="outline" :disabled="lock" @click="pick(false)"><FolderOpen/>选择目录</button></span>
        </label>
        <label>本机状态目录 CODEX_SQLITE_HOME
          <span class="tools"><input v-model="sqlite" required :disabled="lock"><button type="button" class="outline" :disabled="lock" @click="pick(true)"><FolderOpen/>选择目录</button></span>
        </label>
        <button v-if="changed" class="primary" :disabled="lock">载入路径</button>
      </form>
      <form class="cx-toolbar" @submit.prevent="s.run('register',{name})">
        <input v-model="name" aria-label="工作区名称" :disabled="lock || changed" maxlength="64" required>
        <button class="outline" :disabled="lock || changed"><Plus/>登记当前配置</button>
      </form>
    </div>
    <div class="cx-panel">
      <h2>已登记工作区<small>{{m.entries.length}}</small></h2>
      <p v-if="!m.entries.length">登记后可在不同的共享目录和本机 SQLite 之间切换。</p>
      <div v-for="e in m.entries" :key="e.id" class="line">
        <div class="info"><strong>{{e.name}}</strong><p>共享目录　{{e.codex_home}}</p><p>本机目录　{{e.sqlite_home}}</p></div>
        <button class="outline" :disabled="lock || e.id===m.workspace.id" @click="s.run('select',{id:e.id})">{{e.id===m.workspace.id?'已载入':'载入工作区'}}</button>
        <button title="移除登记" :disabled="lock" @click="s.run('unregister',{id:e.id})"><Trash2/></button>
      </div>
    </div>
  </template>
  <template v-else-if="s.tab==='restore'">
    <div class="cx-panel">
      <header><h2><Camera/>本地快照</h2><p>当前账号 {{m.owner || '未确认'}} · {{m.roots.length}} 个目录</p></header>
      <form class="cx-toolbar" @submit.prevent="save">
        <input v-model.trim="snapshot" placeholder="输入快照名称" aria-label="快照名称" required maxlength="64">
        <button class="outline" :disabled="!!s.busy || !m.consistent || !snapshot">保存快照</button>
      </form>
      <details v-if="m.roots.length"><summary>当前目录</summary><p v-for="path in m.roots" :key="path">{{path}}</p></details>
    </div>
    <div class="cx-panel">
      <header><h2><ArrowDownToLine/>恢复预览</h2><span class="cx-pill">{{m.sources.length}} 个来源</span></header>
      <div v-if="!m.canWrite" class="cx-notice warn"><ShieldAlert/><span>{{m.process || '当前无法写入，请核对登录、状态文件与未完成操作。'}}</span>
        <button @click="s.tab='diagnostics'">状态诊断</button></div>
      <p v-if="!m.sources.length">没有可用的其他账号或快照。可先在来源账号保存快照。</p>
      <template v-else>
        <select class="cx-source" v-model.number="choice" aria-label="恢复来源">
          <option v-for="(item,i) in m.sources" :key="item.id" :value="i">{{item.title}} · {{item.count}} 个目录 {{item.created || ''}}</option>
        </select>
        <div class="line"><strong>从 {{source?.owner}} 恢复到 {{m.owner}}</strong>
          <button :disabled="!available.length || !m.canWrite" @click="selected=selected.length===available.length?[]:[...available]">{{selected.length===available.length?'取消全选':'全选可新增'}}</button>
        </div>
        <label v-for="r in source?.rows" :key="r.path" class="line cx-path">
          <input type="checkbox" v-model="selected" :value="r.path" :disabled="!m.canWrite || r.status!=='Add' || !!s.busy">
          <span class="info">{{r.path}}</span><span :class="{live:r.status==='Add'}">{{statuses[r.status]}}</span>
        </label>
        <footer><p>仅新增选中的目录入口，保留原目录和项目文件。</p>
          <button class="primary" :disabled="!m.canWrite || !selected.length || !!s.busy" @click="restore">备份并恢复 {{selected.length}} 项</button></footer>
      </template>
    </div>
  </template>
  <template v-else-if="s.tab==='history'">
    <div v-if="!m.history.length" class="empty"><Undo2/><h3>暂无操作记录</h3><p>恢复、撤销和账号同步的记录会显示在这里。</p></div>
    <div class="cx-panel" v-for="r in m.history" :key="r.id">
      <header><h2>{{r.kind}} <small>{{phases[r.phase]}}</small></h2><p>{{r.created}}</p></header>
      <p>{{r.owner}} · {{r.paths.length}} 个目录变更</p>
      <details><summary>变更和备份位置</summary><p v-for="path in r.paths" :key="path">{{path}}</p><p>备份　{{r.backup}}</p></details>
      <div class="actions" v-if="r.pending || r.undoable">
        <button v-if="r.pending" class="danger" :disabled="!!s.busy || !!m.process" @click="s.run('repair',{id:r.id})">回滚未完成操作</button>
        <button v-else class="outline" :disabled="!!s.busy" @click="s.run('undo',{id:r.id})"><Undo2/>撤销本次恢复</button>
      </div>
    </div>
  </template>
  <template v-else>
    <div class="cx-panel">
      <header><h2><CheckCircle2 v-if="m.consistent" class="live"/><ShieldAlert v-else class="warn"/>状态文件</h2>
        <span class="badge" :class="{live:m.canWrite}">{{m.canWrite?'可恢复':'恢复暂停'}}</span></header>
      <p v-for="e in m.errors" :key="e" class="error">{{e}}</p>
      <p v-for="w in m.warnings" :key="w" class="warn">{{w}}</p>
      <div v-if="m.conflict" class="line">
        <div><p>JSON　{{short(m.conflict.json)}}　SQLite　{{short(m.conflict.sqlite)}}</p><p>当前登录　{{m.current?short(m.current):'未确认'}}</p></div>
        <button class="primary" :disabled="lock || !m.current || !!m.process || m.pending" @click="s.run('fix')">备份并修复账号</button>
      </div>
      <p v-for="(line,i) in m.diagnostic" :key="i">{{line}}</p>
      <div class="line"><div><strong>本机数据与备份位置</strong><p>{{m.vault}}</p></div></div>
    </div>
    <div class="cx-panel">
      <header><h2>本机进程<small>{{m.processes.length}}</small></h2>
        <button class="outline error" :disabled="lock || !m.processes.length" @click="s.run('quit')">退出所有 Codex 进程</button></header>
      <p class="warn" v-if="m.process">{{m.process}}</p>
      <p v-for="p in m.processes" :key="p.label">{{p.label}}</p>
      <p v-if="!m.processes.length && !m.process">没有检测到正在运行的 Codex 进程。</p>
      <p v-if="m.processes.some(p=>p.host)" class="error">进程中包含 ChatGPT，确认后将关闭整个应用，请先保存任务。</p>
    </div>
  </template>
</template>
