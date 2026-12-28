<script setup lang="ts">
import {computed,ref,watch} from 'vue'
import {Copy,Plug,Terminal,Trash2,Unplug} from 'lucide-vue-next'
import {api,endpoint,environment,running,session,states,type Entry} from './session'
import {createRemote,siteKey,timing} from './remote'
import {names,templates} from './library'
import PortCheck from './PortCheck.vue'
import Sources from './Sources.vue'
import Profiles from './Profiles.vue'
import Health from './Health.vue'

const props=defineProps<{item:Entry}>()
const s=session(),r=createRemote(()=>props.item)
const shell=computed(()=>r.host.applied_changes.find(c=>c.target==='shell'))
const legacy=computed(()=>shell.value&&!shell.value.pending&&!shell.value.owner_id)
const pending=computed(()=>!r.report && r.host.applied_changes.some(c=>c.pending && c.target.startsWith('mirror:')))
const views={sources:'软件源',health:'网络体检',profiles:'环境模板'}
const dialog=ref<HTMLDialogElement>()
const selected=computed(()=>r.plans.filter(p=>p.token && p.selected))
watch(()=>r.preview,value=>value?dialog.value?.showModal():dialog.value?.close(),{flush:'post'})
watch(()=>s.active,v=>{if(!v)r.preview=''})
watch(()=>s.busy?'':s.template,name=>{
  if(!name||s.page!=='mirrors')return
  r.profile=name
  r.tab='profiles'
  const profile=templates().find(p=>p.name===name)
  s.template=''
  if(profile)s.run('正在预检…',()=>r.preflight(profile,[r.host]))
  else s.notify('所选模板已不存在',true)
},{immediate:true,flush:'post'})

async function remove(){
  const h=r.host
  if(h.applied_changes.length)return s.notify(h.applied_changes.some(c=>c.target.startsWith('mirror:'))?'请先到镜像源管理扫描并恢复已管理的源':'请先移除并恢复 Shell 配置',true)
  if(!await s.ask('删除主机「'+h.name+'」？','将停止该主机的隧道并移除记录，保留本机 SSH Config 文件。','确认删除'))return
  s.run('正在删除主机…',async()=>{
    await api('delete_host',{id:h.id})
    s.id=''
    s.page='hosts'
    await s.refresh()
    s.notify('主机已删除')
  })
}
const mirrors=ref(''),config=ref<{compose:string,daemon:string}>()
watch(()=>s.page,page=>{
  if(page==='docker'){mirrors.value=r.host.docker_registry_mirrors.join('\n');config.value=undefined}
},{immediate:true})
function docker(){
  s.run('正在生成配置…',async()=>{
    if(s.dirty){
      const host={...r.host,docker_registry_mirrors:mirrors.value.split('\n').map(x=>x.trim()).filter(Boolean),applied_changes:[]}
      await api('save_host',{host})
      s.dirty=false
      await s.refresh()
    }
    config.value=await api('docker_config',{id:r.host.id})
  })
}
</script>
<template>
  <div>
    <fieldset v-if="s.page==='operations'" :disabled="!!s.busy">
      <section class="pg-panel">
        <header><h2><Plug/>SSH 隧道</h2><span class="badge" :class="{live:r.connected}">{{states[item.status]}}</span></header>
        <p>{{r.host.username}}@{{r.host.host}}:{{r.host.port}} · {{r.host.local_proxy.host}}:{{r.host.local_proxy.port}} → {{endpoint(r.host)}}</p>
        <p class="error">{{item.error||item.traffic?.error}}</p>
        <footer>
          <PortCheck :host="r.host" :protected-shell="!!shell" :automatic="item.forward_failed&&!running(item)" :disabled="running(item)" @use="s.suggested=$event;s.go('edit')"/>
          <div class="tools"><button @click="s.command(item,'test_ssh')">测试 SSH</button>
            <button :class="running(item)?'outline':'primary'" @click="s.command(item,running(item)?'stop_tunnel':'start_tunnel')">
              <Unplug v-if="running(item)"/><Plug v-else/>{{running(item)?'停止隧道':'开启隧道'}}
            </button>
          </div>
        </footer>
      </section>
      <section class="pg-panel">
        <header><h2><Terminal/>Shell 环境</h2>
          <button class="outline" @click="s.copy(environment(r.host))"><Copy/>复制环境变量</button>
        </header>
        <p>{{shell?.pending?'上次写入结果未知，请核对并移除本机配置块。':legacy?'旧版 Shell 会自动设置代理，升级后可按需启停。':shell?'命令已安装，在 Bash 中用 pg 开启代理，upg 关闭。':'开启隧道后可安装 Bash 命令，按需启用当前终端的代理。'}}</p>
        <div class="pg-inline">
          <button v-if="!shell||legacy" class="outline" :disabled="!r.connected" @click="s.changeShell(item,true)">{{legacy?'升级为命令模式':'应用到 Shell'}}</button>
          <button v-else-if="!shell.pending" class="outline" :disabled="!r.connected" @click="s.copy('source ~/.bashrc && pg')">复制激活命令</button>
          <button v-if="shell" class="error" @click="s.changeShell(item,false)">{{shell.pending?'核对并移除配置块':'移除并恢复'}}</button>
        </div>
      </section>
      <section class="pg-panel">
        <header><h2>代理测试</h2><div class="tools">
          <button @click="r.tab='health';s.go('mirrors')">网络体检</button>
          <button class="outline" :disabled="!r.connected||!r.host.proxy_tests.length" @click="s.run('正在测试代理…',()=>r.quick())">全部测试</button>
        </div></header>
        <p>{{r.connected?'仅通过隧道测试，网络体检可对比直连和代理。':'请先开启 SSH 隧道。网络体检仍可检查直连。'}}</p>
        <div class="line" v-for="t in r.host.proxy_tests" :key="t.id"><span class="pg-icon">{{t.icon}}</span>
          <div class="info">{{t.name}}<p>{{t.url}}</p></div>
          <p>{{timing(r.samples[siteKey(t.url)])}}</p><button :disabled="!r.connected" @click="s.run('正在测试 '+t.name+'…',()=>r.quick(t.id))">测试</button>
        </div>
      </section>
      <button class="error" @click="remove"><Trash2/>删除主机</button>
    </fieldset>
    <fieldset v-if="s.page==='docker'" :disabled="!!s.busy">
      <section class="pg-panel"><header><h2>Docker 镜像加速</h2><button class="primary" @click="docker">{{s.dirty?'保存并生成配置':'生成配置'}}</button></header>
        <label>镜像地址 · 每行一个 HTTP 或 HTTPS 地址<textarea rows="4" v-model="mirrors" placeholder="https://registry.example.com" @input="s.dirty=true;config=undefined"/></label>
        <p>仅保存到当前主机配置。请使用可信的镜像服务，生成的内容需自行部署。</p>
      </section>
      <section v-for="(text,key) in config" :key="key" class="pg-panel">
        <header><h2>{{key==='compose'?'Compose · runtime + build':'Docker daemon · registry mirrors'}}</h2><button class="outline" @click="s.copy(text)"><Copy/>复制</button></header>
        <textarea readonly :value="text" :rows="key==='compose'?12:6" :aria-label="key"/>
      </section>
    </fieldset>
    <fieldset v-if="s.page==='mirrors'" :disabled="!!s.busy">
      <header><div class="segmented"><button v-for="(name,key) in views" :key="key" :aria-pressed="r.tab===key" @click="r.tab=key">{{name}}</button></div>
        <p v-if="r.report">{{r.report.info.system}} · {{r.report.info.arch}} · {{r.scanned}} 扫描</p>
      </header>
      <div v-if="r.interrupted||pending" class="pg-note pg-warn">有远程操作需要核对，请确认 SSH 连接和配置记录。<button @click="s.run('正在重新检查…',r.reconnect)">重新连接并扫描</button></div>
      <div class="pg-note" v-if="r.summary">{{r.summary}} <button @click="r.summary=''">关闭</button></div>
      <Sources v-if="r.tab==='sources'"/>
      <Health v-else-if="r.tab==='health'"/>
      <Profiles v-else/>
    </fieldset>
    <dialog ref="dialog" class="pg-large" @cancel.prevent="r.preview=''">
      <template v-if="r.preview">
        <h3>{{r.preview}}</h3>
        <p>仅应用勾选项。APT 影响所有用户，需管理员权限。pip 影响所选环境。各项独立备份和验证，已成功的项目会保留。</p>
        <p v-if="r.plans[0]?.mode==='restore'">将恢复首次修改前的文件，APT 恢复后需重新运行 apt-get update。</p>
        <p v-else>APT 会更新索引，pip 会模拟安装。验证失败会尝试回滚该项。</p>
        <p v-if="r.plans[0]?.mode==='reset'">APT 切回官方源并注释重复项，保留安全更新和第三方仓库。pip 清除索引设置。</p>
        <div class="pg-import" v-for="p in r.plans" :key="p.host.id+p.tool">
          <label class="pg-inline"><input type="checkbox" v-model="p.selected" :disabled="!p.token"/>
            <strong>{{p.host.name}} · {{names[p.tool]}}</strong>{{p.host.username}}@{{p.host.host}}:{{p.host.port}} · {{p.system}} {{p.venv||p.scope}}
          </label>
          <p>{{p.source===p.url?names[p.tool]:p.source}} {{p.ms!=null?p.ms+' ms':''}} {{p.url}}</p>
          <p v-for="line in p.changes" :key="line">{{line}}</p>
          <p class="pg-warn" v-for="line in p.warnings" :key="line">{{line}}</p>
          <p class="pg-warn">{{p.message}}</p>
        </div>
        <footer class="actions">
          <button v-if="!r.batch && selected.some(p=>p.tool==='apt')" class="outline" @click="s.run('正在生成命令…',()=>r.apply(true))">仅复制 APT 管理员命令</button>
          <button @click="r.preview=''">取消</button>
          <button class="primary" :disabled="!selected.length" @click="s.run('正在应用…',()=>r.apply())">应用勾选项</button>
        </footer>
      </template>
    </dialog>
  </div>
</template>
