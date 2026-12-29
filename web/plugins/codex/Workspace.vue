<script setup lang="ts">
import ChatGPTIcon from './ChatGPTIcon.vue'
import {useTask} from '../../src/activity'
import Notice from '../../src/Notice.vue'
import {computed,ref} from 'vue'
import {Users,Plus,ContactRound,FolderKanban,Settings2,SquareTerminal,RefreshCw,ChevronRight,FlaskConical,ShieldAlert,Check,LoaderCircle} from 'lucide-vue-next'
import {useSession} from './session'
import Accounts from './Accounts.vue'
import OriginalAccounts from './OriginalAccounts.vue'
import Workspaces from './Workspaces.vue'
import Settings from './Settings.vue'
import './style.css'

const props=defineProps<{active:boolean}>()
const s=useSession(()=>props.active)
useTask('codex',()=>s.busy ? {
  label:s.login?'正在登录':s.busy==='switch'?'切换账号':s.busy==='refresh'?'刷新额度':'处理账号数据',
  cancel:s.login || s.progress?.switch?.canCancel ? ()=>s.control('cancel') : undefined
}:undefined)
const menu=[
  {id:'accounts',name:'账号管理',icon:Users},
  {id:'originals',name:'原始账号',icon:ContactRound},
  {id:'workspaces',name:'工作区管理',icon:FolderKanban},
  {id:'settings',name:'偏好设置',icon:Settings2},
] as const
const originals=ref<InstanceType<typeof OriginalAccounts>>()
const title=computed(()=>menu.find(m=>m.id===s.page)?.name)
const m=computed(()=>s.model)
const step=computed(()=>s.progress?.switch)
</script>

<template>
  <div class="cx plugin-workspace" data-id="codex">
    <aside class="plugin-nav">
      <div class="plugin-brand"><div class="app-icon"><ChatGPTIcon/></div><div><h3>Codex</h3><p>账号管家</p></div></div>
      <button v-for="item in menu" :key="item.id" :class="{separated:item.id==='settings'}" :aria-current="s.page===item.id?'page':undefined"
        @click="s.navigate(item.id)"><component :is="item.icon"/>{{item.name}}
        <small v-if="item.id==='accounts'">{{m?.cards.length}}</small>
        <small v-if="item.id==='settings' && s.clientDirty" aria-hidden="true" title="有未保存的修改">●</small>
        <ShieldAlert v-if="item.id==='workspaces' && m?.pending" class="error"/>
      </button>
      <div v-if="m" class="cx-location">
        <p>当前工作区</p>
        <button @click="s.navigate('workspaces')" :title="m.workspace.codex_home"><span>{{m.workspace.name}}</span><ChevronRight/></button>
        <button class="outline" :disabled="!!s.busy" @click="s.run(m.demo?'local':'demo')">
          <FlaskConical/>{{m.demo?'返回本机数据':'体验示例'}}
        </button>
      </div>
    </aside>
    <main class="cx-scroll plugin-scroll" :key="s.page">
      <div class="cx-page plugin-page">
        <header>
          <h1>{{title}} <small v-if="m?.demo" class="cx-pill">隔离示例</small></h1>
          <div class="tools">
            <button v-if="s.page==='accounts' && m && !m.demo" class="outline" :disabled="!!s.busy" @click="s.run('launch')"><SquareTerminal/>启动 Codex</button>
            <button class="outline" :disabled="!!s.busy" @click="m?s.refresh():s.run('scan')" title="刷新状态与额度 ⌘R">
              <RefreshCw :class="{'cx-spin':s.busy==='refresh'}"/>{{s.busy==='refresh'?'刷新中':'刷新'}}
            </button>
            <button class="primary" v-if="m && !m.demo && s.page==='accounts'" :disabled="!!s.busy" @click="s.run('add')"><Plus/>添加账号</button>
            <button class="primary" v-if="m && !m.demo && s.page==='originals'" :disabled="!!s.busy" @click="originals?.open()"><Plus/>新增原始账号</button>
          </div>
        </header>
        <Notice v-if="s.error || s.message" class="cx-notice" :error="!!s.error" @close="s.error=s.message=''">
          <Check v-if="!s.error"/><span>{{s.error || s.message}}</span>
        </Notice>
        <template v-if="m">
          <div v-if="m.pending || m.conflict" class="cx-notice warn"><ShieldAlert/>
            <span>{{m.pending?'工作区有未完成的操作，请核对备份并回滚。':'JSON 与 SQLite 的当前账号不一致，目录恢复已暂停。'}}</span>
            <button v-if="m.pending" class="outline" @click="s.navigate('workspaces','history')">操作历史</button>
            <button v-else class="outline" @click="s.navigate('workspaces','diagnostics')">检查状态</button>
          </div>
          <Accounts v-if="s.page==='accounts'" :s="s" :m="m" :key="m.workspace.codex_home"/>
          <OriginalAccounts ref="originals" v-else-if="s.page==='originals'" :s="s" :m="m"/>
          <Workspaces v-else-if="s.page==='workspaces'" :s="s" :m="m"/>
          <Settings v-else :s="s" :m="m"/>
        </template>
        <div v-else-if="s.busy" class="empty"><LoaderCircle class="cx-spin"/>正在读取本机账号</div>
      </div>
    </main>
    <div v-if="s.login || s.busy==='switch'" class="cx-cover">
      <section class="cx-panel" role="dialog" aria-label="操作进度">
        <header><h2><LoaderCircle class="cx-spin"/>{{s.login?'浏览器授权':'切换账号'}}</h2></header>
        <template v-if="s.login">
          <p>请在默认浏览器中完成授权。回调最长等待 120 秒，关闭网页后可在这里取消。</p>
          <div class="actions"><button :disabled="!s.progress?.browser" class="outline" @click="s.control('browser')">重新打开浏览器</button>
            <button @click="s.control('cancel')">取消登录</button></div>
        </template>
        <template v-else-if="step">
          <div v-for="(label,i) in step.labels" :key="label" class="line">
            {{label}}<p :class="{live:i===step.step}">{{step.skipped[i]?'已跳过':i<step.step?'已完成':i===step.step?'处理中':'等待'}}</p>
          </div>
          <div v-if="step.canCancel" class="actions"><button class="outline" @click="s.control('cancel')">取消切换</button></div>
        </template>
      </section>
    </div>
  </div>
</template>
