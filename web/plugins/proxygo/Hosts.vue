<script setup lang="ts">
import {useSleeping} from '../../src/activity'
const sleeping = useSleeping()
import {computed,ref} from 'vue'
import {ArrowDown,ArrowUp,ChevronRight,Copy,Container,Ellipsis,Settings2,Terminal,Monitor,Network,Plug,Search,Server,Unplug,X} from 'lucide-vue-next'
import {api,bytes,environment,running,session,states,type Entry} from './session'
import PortCheck from './PortCheck.vue'
const s=session()
const more=ref('')
const shell=(item:Entry)=>item.host.applied_changes.find(c=>c.target==='shell')
const monitor=s.page==='connections'
const query=ref(''), filter=ref('')
const active=computed(()=>s.hosts.filter(running))
const totals=computed(()=>s.hosts.reduce((t,h)=>{
  t.up+=h.traffic?.up_rate||0
  t.down+=h.traffic?.down_rate||0
  t.streams+=h.traffic?.streams?.length||0
  return t
},{up:0,down:0,streams:0}))
const search=computed(()=>query.value.trim().toLowerCase())
const list=computed(()=>s.hosts.filter(item=>{
  const h=item.host
  return (!filter.value || (filter.value==='active'?running(item):filter.value==='closed'?!running(item):filter.value===item.status))
    && (!search.value || [h.name,h.host,h.username,h.remote_port,h.local_proxy.host,h.local_proxy.port].join(' ').toLowerCase().includes(search.value))
}))
function duration(item:Entry) {
  if(!item.connected_at || item.status!=='connected') return item.disconnected_at?'上次断开 '+new Date(item.disconnected_at*1000).toLocaleString():'尚无连接记录'
  const seconds=Math.max(0,Math.floor(Date.now()/1000)-item.connected_at)
  return '已连接 '+Math.floor(seconds/3600)+'h '+Math.floor(seconds/60)%60+'m '+seconds%60+'s'
}
function points(item:Entry,key:'up'|'down') {
  const arr=item.traffic?.samples||[]
  const max=Math.max(1,...arr.flatMap(p=>[p.up,p.down]))
  return arr.map((p,i)=>i*200/Math.max(1,arr.length-1)+','+(38-p[key]*36/max)).join(' ')
}
async function stopAll(){
  const items=active.value
  if(await s.ask('停止全部 SSH 隧道？','将停止当前 '+items.length+' 条隧道及其 TCP 转发连接。','停止全部')) {
    await s.run('正在停止隧道…',async()=>{
      try {for(const {host} of items) await api('stop_tunnel',{id:host.id})}
      finally {await s.refresh()}
      s.notify('已停止 '+items.length+' 条隧道')
    })
  }
}
</script>
<template>
  <div v-if="monitor" class="pg-panel metrics">
    <div><b>{{active.length}}</b>运行中</div><div><b>{{totals.streams}}</b>TCP 连接</div>
    <div><b><ArrowUp/> {{bytes(totals.up)}}/s</b>实时上传</div><div><b><ArrowDown/> {{bytes(totals.down)}}/s</b>实时下载</div>
  </div>
  <div v-if="s.hosts.length" class="pg-inline pg-filter">
    <label class="pg-search info"><Search/><input type="search" v-model="query" placeholder="搜索主机、用户或端口" aria-label="搜索主机"/></label>
    <select v-model="filter" aria-label="连接状态">
      <option value="">全部状态</option><option value="active">运行中 · {{active.length}}</option><option value="closed">非活跃 · {{s.hosts.length-active.length}}</option>
      <option v-for="(name,key) in states" :value="key" :key="key">{{name}}</option>
    </select>
    <button v-if="monitor" class="outline error" :disabled="!active.length || !!s.busy" @click="stopAll">停止全部</button>
  </div>
  <div v-if="!s.hosts.length" id="welcome" class="empty">
    <div class="tiles"><Monitor/><Server/></div>
    <h3>{{s.updated?'还没有 SSH 主机':'正在读取主机'}}</h3>
    <p>添加服务器或导入 SSH Config，将本机代理转发到远端。</p>
    <button v-if="monitor" class="outline" @click="s.go('hosts')">管理主机</button>
    <button v-else class="outline" @click="s.go('edit','')"><Plug/>添加第一台主机</button>
  </div>
  <div v-else-if="!list.length" class="empty"><h3>没有匹配的主机</h3><button @click="filter=query=''">清空筛选</button></div>
  <div :class="{'pg-hosts':!monitor}">
    <article v-for="item in sleeping ? [] : list" :key="item.host.id" class="pg-panel host-item">
      <header>
        <button class="pg-link info" :disabled="!!s.busy" @click="s.go('operations',item.host.id)">
          <span class="pg-icon"><Server/></span>
          <span class="info"><strong>{{item.host.name}}</strong><small>{{item.host.username}}@{{item.host.host}}:{{item.host.port}}</small></span>
        </button>
        <span class="badge" :class="{live:item.status==='connected','pg-warn':running(item) && item.status!=='connected'}">{{states[item.status]}} {{item.retry_in?item.retry_in+'s':''}}</span>
      </header>
      <p class="pg-inline"><Network/>{{item.host.local_proxy.kind.toUpperCase()}} · {{item.host.local_proxy.host}}:{{item.host.local_proxy.port}} → 127.0.0.1:{{item.host.remote_port}}</p>
      <p class="error" v-if="item.error || item.traffic?.error">{{item.error || item.traffic?.error}}</p>
      <PortCheck v-if="item.forward_failed" automatic :host="item.host" :disabled="!!s.busy" :protected-shell="!!shell(item)"
        @use="s.suggested=$event;s.go('edit',item.host.id)"/>
      <template v-if="monitor">
        <div class="line">
          <div class="info"><p>{{duration(item)}} · {{item.reconnect_count||0}} 次重连</p>
            <p v-if="item.history?.length">{{item.history.length}} 次历史会话 · {{item.history[0].reason}}</p>
            <p>↑ {{bytes(item.traffic?.up)}} · {{bytes(item.traffic?.up_rate)}}/s　 ↓ {{bytes(item.traffic?.down)}} · {{bytes(item.traffic?.down_rate)}}/s</p>
          </div>
          <svg v-if="item.traffic?.samples?.length" class="pg-chart" viewBox="0 0 200 40" aria-label="最近 30 秒上传与下载">
            <polyline :points="points(item,'up')" stroke="var(--accent)" fill="none"/><polyline :points="points(item,'down')" stroke="var(--success)" fill="none"/>
          </svg>
        </div>
        <div v-if="item.traffic?.streams?.length" class="pg-inline">TCP 连接
          <button v-for="stream in item.traffic.streams" :key="stream" class="pg-tag" :disabled="!!s.busy" :title="'关闭 TCP 连接 '+stream" @click="s.command(item,'close_stream',{stream})">#{{stream}}<X/></button>
        </div>
      </template>
      <footer>
        <button :disabled="!!s.busy" @click="s.go('operations',item.host.id)">管理<ChevronRight/></button>
        <button :aria-expanded="more===item.host.id" :aria-label="'更多操作 · '+item.host.name" title="更多操作"
          @click="more=more===item.host.id?'':item.host.id"><Ellipsis/></button>
        <button :disabled="!!s.busy" @click="s.command(item,'test_ssh')">测试 SSH</button>
        <button class="outline" :disabled="!!s.busy" @click="s.command(item,running(item)?'stop_tunnel':'start_tunnel')">
          <Unplug v-if="running(item)"/><Plug v-else/>{{running(item)?'停止隧道':'开启隧道'}}
        </button>
      </footer>
      <fieldset class="pg-inline pg-shortcuts" v-if="more===item.host.id" :disabled="!!s.busy">
        <button @click="s.go('edit',item.host.id)"><Settings2/>编辑主机</button>
        <button @click="s.go('docker',item.host.id)"><Container/>Docker</button>
        <button @click="s.copy(environment(item.host))"><Copy/>复制环境变量</button>
        <button :disabled="!shell(item) && item.status!=='connected'" @click="s.changeShell(item,!shell(item))">
          <Terminal/>{{shell(item)?.pending?'核对并移除 Shell 配置':shell(item)?'移除 Shell 配置':'安装 Shell 命令'}}
        </button>
      </fieldset>
    </article>
  </div>
</template>
