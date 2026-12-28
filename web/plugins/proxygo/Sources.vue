<script setup lang="ts">
import {computed,ref,watch} from 'vue'
import {Boxes,Plus,Star,X} from 'lucide-vue-next'
import {session} from './session'
import {remote,timing,type SourceData} from './remote'
import {library,names,temporary,tools,validUrl,type Source} from './library'

const s=session(),r=remote()
const data=computed(()=>r.report?.[r.tool])
const repo=computed(()=>data.value?.repo||'')
const prefs=ref(library(repo.value))
watch(repo,value=>prefs.value=library(value))
const sources=computed(()=>[...(data.value?.candidates||[]), ...prefs.value.custom].map(src=>({
  ...src,star:prefs.value.stars.includes(src.url),custom:prefs.value.custom.includes(src)
})).sort((a,b)=>Number(b.star)-Number(a.star)))
const results=computed(()=>r.results[r.tool]||{})
const best=computed(()=>sources.value.map(c=>results.value[c.url]).filter(v=>v&&!v.error&&!v.skipped).sort((a,b)=>a.ms-b.ms||(b.kbps||0)-(a.kbps||0))[0])
const selected=computed({
  get:()=>sources.value.find(v=>v.url===r.choices[r.tool])?.url||sources.value.find(v=>v.url===data.value?.current?.replace(/\/$/,''))?.url||sources.value[1]?.url||sources.value[0]?.url,
  set:value=>r.choices[r.tool]=value
})
const environments=computed(()=>r.host.applied_changes.filter(c=>c.target.startsWith('mirror:pip:')).map(c=>c.target.slice(11)))
const recovery=computed(()=>data.value?.recovery)
const path=computed(()=>recovery.value?.kind==='backup'?recovery.value.backup||recovery.value.directory:recovery.value?.path)
const blocked=computed(()=>!!(data.value?.blocked||data.value?.pending||recovery.value))
const unset=computed(()=>data.value?.overrides?.filter(k=>/^PIP_(INDEX_URL|EXTRA_INDEX_URL|NO_INDEX|CONFIG_FILE)$/.test(k)).join(' '))
const dialog=ref<HTMLDialogElement>(),draft=ref<Source>({name:'',url:''}),old=ref(''),error=ref(''),env=ref(r.venv)
function status(d:SourceData){
  return d.error?'不可用':d.blocked?'已保护':d.pending?'待恢复':d.issues?.length?'需检查':d.managed?'本机管理':'已扫描'
}
function edit(src?:Source){
  old.value=src?.url||''
  draft.value={name:src?.name||'',url:old.value}
  error.value=''
  dialog.value?.showModal()
}
function persist(next:ReturnType<typeof library>){
  localStorage.setItem('mirrors:'+repo.value,JSON.stringify(next))
  prefs.value=next
}
function save(){
  const name=draft.value.name,url=draft.value.url.replace(/\/+$/,'')
  if(!name||!validUrl(url))return error.value='请填写名称和可信的 HTTPS 地址，不支持凭据或查询参数'
  if(sources.value.some(c=>c.url===url && url!==old.value))return error.value='地址已存在'
  try{
    const custom=prefs.value.custom.filter(c=>c.url!==old.value)
    persist({custom:[...custom,{name,url}],stars:prefs.value.stars.map(v=>v===old.value?url:v)})
    selected.value=url
    dialog.value?.close()
  }catch(e){error.value=String(e)}
}
async function change(url:string,remove=false){
  if(remove&&!await s.ask('删除自定义镜像？','仅从本机镜像库移除，服务器配置保持不变。','删除'))return
  const {stars,custom}=prefs.value
  try {
    persist({stars:remove||stars.includes(url)?stars.filter(v=>v!==url):[...stars,url],custom:remove?custom.filter(v=>v.url!==url):custom})
  }catch(e){s.notify(String(e),true)}
}
function scan(scope=r.venv) {
  s.run('正在读取远程配置…',async()=>{
    if(scope!==r.venv)r.choices.pip=undefined
    r.venv=scope.replace(/\/+$/,'')
    await r.scan()
  })
}
function prepare(mode:'reset'|'set'|'restore'|'clean',url=''){
  s.run('正在生成变更预览…',()=>r.prepare(mode,url))
}
</script>
<template>
  <section>
    <header><p>通过 SSH 读取 APT 和 pip 配置，远端需安装 Python 3.8+。</p>
      <div class="tools"><button @click="prepare('reset')">恢复默认源</button>
        <button class="primary" @click="scan()">{{r.report?'重新扫描':'扫描配置'}}</button>
      </div>
    </header>
    <div v-if="!r.report" class="empty"><Boxes/><h3>查看这台主机的软件源</h3><p>扫描只读取配置，无需开启隧道。写入前可逐项确认。</p></div>
    <template v-else-if="data">
      <div class="pg-grid">
        <button v-for="t in tools" :key="t" class="pg-source" :aria-pressed="t===r.tool" @click="r.tool=t">
          <strong>{{names[t]}} · {{status(r.report[t])}}</strong><small class="pg-ellipsis">{{r.report[t].current||r.report[t].error}}</small>
        </button>
      </div>
      <section class="pg-panel">
        <h2>{{r.tool==='apt'?'系统软件源 · 全部用户':r.venv?'虚拟环境 · '+r.venv:'pip · 当前用户'}}</h2>
        <template v-if="r.tool==='pip'">
          <p>仅填写可信的远端虚拟环境绝对目录。扫描时会运行其中的 Python，留空使用当前用户。</p>
          <div class="pg-inline"><input aria-label="远程虚拟环境目录" class="info" placeholder="/home/dev/project/.venv" v-model.trim="env"/>
            <button class="outline" @click="scan(env)">切换环境并扫描</button>
          </div>
          <button v-for="v in environments" :key="v" @click="env=v;scan(v)">查看已管理的 {{v}}</button>
        </template>
        <p v-if="data.error" class="error">{{data.error}}</p>
        <template v-else>
          <p>写入范围 · {{data.scope}}</p>
          <div class="pg-note pg-warn" v-if="recovery||data.pending">
            <template v-if="recovery?.kind==='owner'">配置由其他设备管理，请原设备先恢复。
              <button @click="s.copy('请在原设备的 ProxyGo 中检查「'+r.host.name+'」的 '+names[r.tool]+' 配置（'+data.scope+'），确认后恢复原配置。')">复制交接说明</button>
            </template>
            <template v-else-if="recovery && recovery.kind!=='pending'">
              {{recovery.kind==='backup'?'首次备份未通过校验，请从可信副本找回备份。':'检测到外部修改，请核对文件和上次记录。'}}
              <p>配置文件 · {{recovery.path}}</p><p v-if="path!==recovery.path">备份位置 · {{path}}</p>
              <p v-if="recovery.expected">记录的 SHA-256 · {{recovery.expected==='missing'?'文件不存在':recovery.expected}}</p>
              <button v-if="path" @click="s.copy(path)">复制核对路径</button>
            </template>
            <template v-else>上次写入待核对。<button :disabled="!!data.blocked" @click="prepare('restore')">预览恢复原配置</button></template>
            <button @click="scan()">重新核对</button>
          </div>
          <p class="pg-warn" v-if="data.blocked">{{data.blocked}}</p>
          <p class="pg-warn" v-for="issue in data.issues" :key="issue">{{issue}}</p>
          <p v-for="o in data.origins" :key="o.file+o.line">{{o.key}} · {{o.file}} 第 {{o.line}} 行</p>
          <button v-if="unset" @click="s.copy('unset '+unset)">复制当前终端解除覆盖命令</button>
          <details><summary>配置来源（{{data.layers?.length||0}}）</summary>
            <p v-for="[k,v] in data.layers" :key="k">{{k}} · {{v}}</p>
          </details>
          <details v-if="data.history?.length"><summary>配置历史</summary>
            <p v-for="h in data.history" :key="h.time">{{new Date(h.time*1000).toLocaleString()}} · {{h.event}}</p>
          </details>
        </template>
      </section>
      <section v-if="!data.error" class="pg-panel">
        <header><h2>镜像地址<button :disabled="prefs.custom.length>=8" @click="edit()"><Plus/>自定义</button></h2>
          <div class="tools">
            <select aria-label="测速路径" v-model="r.tunnel" @change="r.results={}"><option :value="false">服务器直连</option><option :value="true">ProxyGo 隧道</option></select>
            <button v-if="best" @click="selected=best.url">选用推荐</button>
            <button class="outline" @click="s.run('正在测速…',()=>r.test(sources.map(c=>c.url)))">全部测速</button>
          </div>
        </header>
        <p>按首字节延迟推荐，写入前会重新验证直连。</p>
        <div class="line" v-for="c in sources" :key="c.url">
          <label class="info"><input type="radio" v-model="selected" :value="c.url" name="source"/>
            <span class="info"><strong>{{c.name}}</strong><small>{{c.url}}</small></span></label>
          <p :class="{live:best?.url===c.url}">{{timing(results[c.url])}}{{best?.url===c.url?' · 推荐':''}}
            <small v-if="results[c.url]?.kbps">{{results[c.url].kbps}} KB/s</small></p>
          <button :aria-label="'收藏 '+c.name" :aria-pressed="c.star" @click="change(c.url)"><Star :class="{'pg-star':c.star}"/></button>
          <template v-if="c.custom"><button @click="edit(c)">编辑</button><button @click="change(c.url,true)">删除</button></template>
          <button @click="s.run('正在测速…',()=>r.test([c.url]))">测试</button>
        </div>
        <footer>
          <button :disabled="blocked" @click="prepare('clean')">{{r.tool==='apt'?'清理重复项':'清理索引设置'}}</button>
          <button :disabled="blocked" @click="prepare('set',data.candidates[0].url)">恢复官方源</button>
          <button :disabled="blocked||!data.managed" @click="prepare('restore')">恢复原配置</button>
          <button class="outline" :disabled="!selected" @click="s.run('正在复制…',()=>temporary(r.tool,r.venv,r.report!.info.suite,selected,s.copy))">复制临时命令</button>
          <button class="primary" :disabled="blocked||!selected" @click="prepare('set',selected)">预览应用</button>
        </footer>
      </section>
    </template>
    <dialog ref="dialog">
      <form @submit.prevent="save">
        <header><h2>{{old?'编辑':'添加'}}自定义镜像</h2><button type="button" @click="dialog?.close()" title="关闭"><X/></button></header>
        <p>仅保存到本机 {{repo}} 镜像库，请勿包含凭据或令牌。</p>
        <label>名称<input v-model.trim="draft.name" maxlength="32" required/></label>
        <label>仓库根地址<input type="url" v-model.trim="draft.url" placeholder="https://example.org/simple" maxlength="512" required/></label>
        <p class="error">{{error}}</p>
        <footer class="actions"><button class="primary">保存镜像</button></footer>
      </form>
    </dialog>
  </section>
</template>
