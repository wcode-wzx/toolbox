<script setup lang="ts">
import {useTask} from '../../src/activity'
import {computed,nextTick,ref,watch} from 'vue'
import ConfirmDialog from '../../src/ConfirmDialog.vue'
import {Camera, Images, HardDrive, ArrowDownUp, Settings2, Wifi, Network, Search, KeyRound, Play, Pause, X, FolderOpen, RefreshCw, Unplug, Aperture, Trash2, CheckCircle2} from 'lucide-vue-next'
import {bytes, phases} from './api'
import {useSession, type Page} from './session'
import Gallery from './Gallery.vue'
import './style.css'

const props=defineProps<{active:boolean}>()
const c=useSession(()=>props.active)
useTask('frameport',()=>c.busy ? {label:c.busy} : undefined)
const forget=ref<HTMLDialogElement>()
const draft=ref(''), projectInput=ref<HTMLInputElement>()
const project=computed(()=>draft.value.trim())
const validName=computed(()=>project.value.length>0 && !/^[.]|[.]$|[\\/:\p{Cc}]/u.test(project.value))
const canStart=computed(()=>!!c.status?.auto && !c.status.browsing && !c.transferring && !c.busy)
const canSubmit=computed(()=>!!c.naming && validName.value && !c.transferring && !c.busy && (c.naming!=='live'||canStart.value))
watch(()=>c.naming,async request=>{
  draft.value=''
  if (request) {await nextTick();projectInput.value?.focus()}
})
function submitName() {
  if (canSubmit.value) c.nameProject(project.value)
}
const menu=[
  {id:'local', name:'本地图库', icon:HardDrive},
  {id:'card', name:'相机照片', icon:Images},
  {id:'tasks', name:'传输任务', icon:ArrowDownUp},
  {id:'connect', name:'相机连接', icon:Wifi},
  {id:'settings', name:'偏好设置', icon:Settings2},
] satisfies {id:Page;name:string;icon:unknown}[]
</script>

<template>
  <div class="fp plugin-workspace" data-id="frameport">
    <aside class="plugin-nav fp-nav">
      <div class="plugin-brand"><div class="app-icon"><Camera/></div><h3>Frameport</h3></div>
      <button v-for="m in menu" :class="{separated:m.id==='connect'}" :key="m.id" :aria-current="c.page===m.id?'page':undefined"
        :disabled="!!c.busy || c.transferring && (m.id==='card' || m.id==='local' && c.status?.browsing)"
        @click="c.go(m.id)">
        <component :is="m.icon"/>{{m.name}}
        <small v-if="m.id==='tasks' && c.transferring && c.job">{{c.job.completed}}/{{c.job.total}}</small>
        <small v-if="m.id==='card' && c.review.size">{{c.review.size}}</small>
      </button>
      <div class="fp-device">
        <span :class="['badge',{live:c.info}]">{{c.info?.model || '相机未连接'}}</span>
        <template v-if="c.info">
          <div v-if="c.info.dual" class="tools">自动同步<button role="switch" aria-label="自动同步" :aria-checked="c.status?.auto"
            :disabled="!!c.busy || c.status?.browsing" @click="c.command('sync',{enabled:!c.status?.auto})"/></div>
          <p v-else>请在机身开启双存以同步</p>
          <div v-if="c.info.dual && c.pixcake" class="tools">联动像素蛋糕
            <button role="switch" aria-label="联动像素蛋糕" :aria-checked="c.pixcake.live"
              :title="c.pixcake.live?'停止联动并结束本次项目':!c.status?.auto?'请先开启自动同步':'将新同步的照片发送到像素蛋糕'"
              :disabled="!!c.busy || (!c.pixcake.live && !canStart)" @click="c.togglePixCake"/>
          </div>
          <p v-if="c.status?.busy">正在接收照片…</p>
          <p v-else-if="c.status?.revision">已同步 {{c.status.revision}} 个文件</p>
          <button v-if="c.status?.demo" class="outline" :disabled="!!c.busy || c.transferring" @click="c.command('simulate')"><Aperture/>模拟拍一张</button>
        </template>
        <button v-else-if="c.page!=='connect'" class="outline" :disabled="!!c.busy" @click="c.go('connect')"><Wifi/>连接相机</button>
        <div v-if="c.pixcake?.project" class="fp-project">
          <strong :title="c.pixcake.project">{{c.pixcake.project}}</strong>
          <div class="tools"><span>已发送 {{c.pixcake.sent}} 个文件</span>
            <button v-if="!c.pixcake.live" :disabled="!!c.busy||c.transferring" title="结束本次联动，下次导入重新命名" @click="c.command('pixcakeLive',{enabled:false})">结束项目</button>
          </div>
        </div>
      </div>
    </aside>
    <section class="fp-body">
      <p v-if="c.pixcake?.error" class="fp-banner error" role="alert">{{c.pixcake.error}}</p>
      <div v-if="c.status?.browsing" class="fp-banner">正在读卡，机身操作和自动同步已暂停
        <button class="outline" :disabled="!!c.busy || c.transferring" @click="c.go('local')">返回拍摄</button>
      </div>
      <div v-if="c.error || c.hint || c.status?.error || c.attempting || c.retryAt" class="fp-banner" role="status">
        <span :class="{error:c.error || !c.hint && c.status?.error}">{{c.attempting ? c.busy : c.error || c.hint || c.status?.error}}</span>
        <div v-if="c.retryAt || c.attempting" class="tools">
          <button v-if="!c.attempting" class="outline" @click="c.retryNow">立即重试</button>
          <button class="outline" @click="c.stopRetry();c.hint=''">停止重连</button>
        </div>
        <button v-else-if="c.error || c.hint" title="关闭提示" @click="c.error=c.hint=''"><X/></button>
      </div>
      <Gallery :key="String(c.local)" v-if="c.page==='local' || c.page==='card'" :c="c"/>
      <div v-else class="fp-scroll plugin-scroll">
        <div v-if="c.page==='connect'" class="fp-page plugin-page">
          <header><h1>相机连接</h1>
            <button v-if="!c.info" class="outline" :disabled="!!c.busy || c.transferring" @click="c.loadProfile"><KeyRound/>读取已保存的相机</button>
          </header>
          <div class="fp-connect">
            <div class="fp-hero">
              <img src="./camera.svg" alt="Sony α6700">
              <h2>{{c.info?.model || 'Sony α6700'}}</h2>
              <p v-if="c.info">{{c.status?.demo?'演示相机 · 照片单独保存':'固件 '+c.info.firmware}}</p>
              <template v-else>
                <p>通过 Wi-Fi 连接相机，即时同步拍摄的照片。</p>
                <button class="outline" :disabled="!!c.busy || c.transferring" @click="c.connect(true)"><Play/>体验演示相机</button>
              </template>
            </div>
            <div v-if="c.info" class="fp-panel">
              <h2 class="live"><CheckCircle2/>相机已连接</h2>
              <div class="line">保存目的地<strong>{{c.info.dual?'目的地 + 拍摄装置':'未开启双存'}}</strong></div>
              <p v-if="c.info.small">当前传输尺寸较小，建议在机身选择「原始」。</p>
              <p v-if="c.info.legacy">此固件在浏览相机照片时会暂停拍摄，浏览后请点「返回拍摄」。</p>
              <p v-if="!c.info.canDelete">当前机身不支持无线删除照片。</p>
              <div class="actions">
                <button class="outline" :disabled="!!c.busy || c.transferring" @click="c.disconnect"><Unplug/>断开连接</button>
                <button class="primary" :disabled="!!c.busy || c.transferring" @click="c.go('card')">浏览照片</button>
              </div>
            </div>
            <form v-else class="fp-panel" @submit.prevent="c.connect()">
              <h2><Network/>局域网连接</h2>
              <label>相机 IP 地址
                <span class="tools"><input required v-model.trim="c.login.host" placeholder="192.168.1.100" list="fp-hosts">
                  <button class="outline" type="button" :disabled="!!c.busy || c.transferring" @click="c.discover"><Search/>搜索相机</button></span>
              </label>
              <datalist id="fp-hosts"><option v-for="host in c.candidates" :key="host" :value="host"/></datalist>
              <div class="tools">
                <label>用户名<input required v-model.trim="c.login.user" autocomplete="off" placeholder="相机用户名"></label>
                <label>密码<input v-model="c.login.password" type="password" :required="!c.saved" autocomplete="off" :placeholder="c.saved?'留空使用已保存密码':'相机密码'"></label>
              </div>
              <label>SHA256 指纹<input required v-model.trim="c.login.fingerprint" spellcheck="false" placeholder="输入相机显示的完整指纹"></label>
              <label class="fp-check"><input type="checkbox" v-model="c.login.remember">将密码和指纹保存到 macOS 钥匙串</label>
              <button class="primary" :disabled="!!c.busy || c.transferring"><Wifi/>{{c.busy || '连接相机'}}</button>
            </form>
          </div>
          <details class="fp-help"><summary>首次连接如何设置相机？</summary>
            <ol><li>将 Mac 与相机接入同一 Wi-Fi，允许本地网络访问，关闭其他遥控应用。</li>
              <li>在机身「网络」中开启访问身份验证和电脑遥控。插入可写的存储卡。</li>
              <li>将保存目的地设为「目的地 + 拍摄装置」，传输尺寸设为「原始」。</li>
              <li>搜索或填写相机 IP，在「访问身份验证信息」中查看用户名、密码与指纹。</li></ol>
          </details>
        </div>

        <div v-else-if="c.page==='tasks'" class="fp-page plugin-page">
          <header><h1>传输任务</h1><button class="outline" @click="c.command('reveal')"><FolderOpen/>打开保存目录</button></header>
          <div v-if="c.job" class="fp-panel">
            <header><h2><ArrowDownUp/>{{c.job.send?'导入像素蛋糕':'下载到本地图库'}}</h2><span :class="{error:c.job.error,live:c.job.phase==='done'}">{{phases[c.job.phase]}}</span></header>
            <progress :value="c.job.completed" :max="c.job.total"/>
            <footer><p>{{c.job.current}}</p><p>{{c.job.completed}} / {{c.job.total}} 个文件</p></footer>
            <p v-if="c.job.error" class="error">{{c.job.error}}</p>
            <p v-if="c.transferring">暂停或取消会等待当前文件传输结束，已保存的照片会保留。</p>
            <p v-else-if="c.job.send && c.job.phase==='done'">已发送打开文件请求，请在像素蛋糕中确认导入结果。</p>
            <div class="actions">
              <template v-if="c.transferring && !['sending','cancelling'].includes(c.job.phase)">
                <button class="outline" @click="c.command('cancel')">取消任务</button>
                <button v-if="c.job.phase==='running'" class="primary" @click="c.command('pause')"><Pause/>暂停</button>
                <button v-else class="primary" @click="c.command('continue')"><Play/>{{c.job.phase==='failed'?'重试':'继续'}}</button>
              </template>
              <button v-else-if="!c.transferring" class="primary" @click="c.go('local')">查看本地图库</button>
            </div>
          </div>
          <div v-else class="empty"><ArrowDownUp/><h3>暂无传输任务</h3><p>在图库中选择照片后，即可下载或导入像素蛋糕。</p></div>
        </div>

        <div v-else class="fp-page plugin-page">
          <header><h1>偏好设置</h1></header>
          <div class="fp-panel">
            <div class="line"><div><strong>自动连接相机</strong><p>打开 Frameport 时读取钥匙串，掉线后自动重试。</p></div>
              <button role="switch" aria-label="自动连接相机" :aria-checked="c.autoConnect" @click="c.autoConnect=!c.autoConnect"/></div>
            <div class="line"><div><strong>预读下一张原片</strong><p>预览相机照片时提前下载下一张，加快翻页。</p></div>
              <button role="switch" aria-label="预读下一张原片" :aria-checked="c.preload" @click="c.preload=!c.preload"/></div>
            <div class="line"><div><strong>原片与缩略图缓存</strong><p>{{c.cache==null?'用量未知':bytes(c.cache)}} / 10 GB · 清理后保留本地图库</p></div>
              <button class="outline" :disabled="c.transferring || !!c.busy" @click="c.command('clearCache')"><RefreshCw/>清理缓存</button></div>
            <div class="line"><div><strong>本地图库</strong><p>~/Pictures/{{c.status?.demo?'Frameport-Demo':'Frameport'}}/</p></div>
              <button class="outline" @click="c.command('reveal')"><FolderOpen/>打开保存目录</button></div>
            <div class="line"><div><strong>独立版选片标记</strong><p>退出独立版后导入喜欢、废片与星级，保留 Toolbox 已有标记。</p></div>
              <button class="outline" :disabled="c.transferring || !!c.busy" @click="c.importReviews">导入标记</button></div>
            <div class="line"><div><strong>相机凭据</strong><p>与独立版 Frameport 共用一条钥匙串记录。</p></div>
              <button class="outline error" :disabled="c.transferring || !!c.busy" @click="forget?.showModal()"><Trash2/>忘记此相机</button></div>
          </div>
          <dialog ref="forget"><h3>忘记已保存的相机？</h3><p>将从 macOS 钥匙串移除登录信息，并关闭自动连接。独立版下次连接时也需要重新输入。</p>
            <div class="actions"><button @click="forget?.close()">取消</button><button class="danger" @click="forget?.close();c.command('forget')">确认移除</button></div>
          </dialog>
        </div>
      </div>
    </section>
    <ConfirmDialog :open="!!c.naming" title="命名像素蛋糕项目" :action="c.naming==='live'?'开启联动':'确认导入'"
      :disabled="!canSubmit" @cancel="c.naming=undefined" @confirm="submitName">
      <label class="fp-name">项目名称
        <input ref="projectInput" v-model="draft" maxlength="60" placeholder="例如，周末人像" autocomplete="off"
          @keydown.enter.prevent="!$event.isComposing && submitName()"/>
      </label>
      <p v-if="project && !validName" class="error">请勿使用斜杠、反斜杠、冒号或首尾句点。</p>
      <p>请先回到像素蛋糕首页。停留在精修页会追加到当前项目。</p>
      <p v-if="c.naming==='live'">从下一张同步的照片开始发送。请保持目标项目的精修页打开，像素蛋糕可能会切到前台。</p>
      <p v-else-if="c.naming">本次发送 {{c.naming.ids.length}} 个文件。后续导入请保持目标项目的精修页打开。</p>
    </ConfirmDialog>
  </div>
</template>
