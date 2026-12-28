<script setup lang="ts">
import { onActivated, ref } from 'vue'
import { Box, Camera, SquareTerminal, Waypoints, Download, HardDrive, RefreshCw, ShieldCheck, Stethoscope, Undo2 } from 'lucide-vue-next'
import { actions, useUpdates, type Action, type ComponentRow } from './updates'

defineProps<{visible:boolean}>()
const updates=useUpdates()
const icons={toolbox:Box,proxygo:Waypoints,codex:SquareTerminal,frameport:Camera,health:Stethoscope,cache:HardDrive}
const queue=ref<ComponentRow[]>([])
const all=ref<HTMLDialogElement>()
function review(){
  queue.value=[...updates.available]
  all.value?.showModal()
}
const dialog=ref<HTMLDialogElement>()
const choice=ref<{row:ComponentRow,action:Action}>()
function ask(row:ComponentRow,action:Action){
  choice.value={row,action}
  dialog.value?.showModal()
}
function confirm(){
  dialog.value?.close()
  if(choice.value)updates.apply(choice.value.row,choice.value.action)
}
onActivated(()=>updates.check())
</script>

<template>
  <section class="home update-center">
    <div class="canvas">
      <header>
        <div><h1>更新中心</h1>
          <p>{{updates.report?.checked?'上次检查 '+new Date(updates.report.checked*1000).toLocaleString():'尚未联网检查'}}
            <span v-if="updates.count"> · {{updates.count}} 项可更新</span></p>
        </div>
        <div class="actions">
          <button class="outline" :disabled="!!updates.pending" @click="updates.check(true)"><RefreshCw/>检查更新</button>
          <button v-if="updates.available.length>1" class="primary" data-batch :disabled="!!updates.pending" @click="review">全部更新 ({{updates.available.length}})</button>
        </div>
      </header>
      <p v-if="updates.failure" role="alert" class="error">{{updates.failure}}</p>
      <p v-else-if="updates.pending||updates.message" role="status">{{updates.pending||updates.message}}</p>
      <div v-if="updates.report" class="card">
        <article v-for="row in updates.report.rows" :key="row.id" :data-id="row.id" :data-version="row.removed?'removed':row.version">
          <span class="app-icon"><component :is="icons[row.id]"/></span>
          <div class="description">
            <strong>{{row.name}}</strong><small>{{row.id==='toolbox'?'主程序':'原生插件'}}</small>
            <p>{{row.removed?'未安装':'v'+row.version}}
              <b v-if="row.target && !row.removed"> → v{{row.target}} · {{row.downloaded?'已下载':((row.size||0)/1048576).toFixed(1)+' MB'}}</b>
              <span v-else-if="row.previous"> · 上一版 v{{row.previous}}</span>
              <span v-else-if="updates.report.checked && !row.removed"> · 暂无更新</span>
            </p>
            <p v-if="row.notes&&!row.removed">{{row.notes}}</p>
            <p v-if="row.warning" class="error">{{row.warning}}</p>
            <p v-if="row.requires">请先升级 Toolbox 到 v{{row.requires}} 或更高版本</p>
          </div>
          <div class="actions">
            <button v-if="row.removed" class="outline" data-action="restore" :disabled="!!updates.pending" @click="ask(row,'restore')">重新安装</button>
            <template v-else>
              <button v-if="row.id!=='toolbox'" data-action="remove" :disabled="!!updates.pending" @click="ask(row,'remove')">卸载</button>
              <button v-if="row.previous" class="outline" data-action="rollback" :disabled="!!updates.pending" @click="ask(row,'rollback')"><Undo2/>回滚</button>
              <template v-if="row.target && !row.requires">
                <button v-if="!row.downloaded" class="outline" data-action="download" :disabled="!!updates.pending" @click="updates.apply(row,'download')"><Download/>下载</button>
                <button class="primary" data-action="install" :disabled="!!updates.pending" @click="ask(row,'install')">{{row.id==='toolbox'?'更新并重启':'立即更新'}}</button>
              </template>
            </template>
          </div>
        </article>
      </div>
      <p class="hint"><ShieldCheck/>安装前验证签名。原生插件独立更新，保留上一个版本。<RouterLink to="/store">管理 Web 插件</RouterLink></p>
      <h2>更新偏好</h2>
      <div class="card">
        <div class="line"><div><strong>发布通道</strong><p>{{updates.channel==='beta'?'测试版可能不稳定，切回稳定版不会自动降级。':'仅接收正式发布的版本。'}}</p></div>
          <div class="segmented">
            <button v-for="channel in (['stable','beta'] as const)" :key="channel" :aria-pressed="updates.channel===channel" :disabled="!!updates.pending"
              @click="updates.check(false,channel)">{{channel==='stable'?'稳定版':'测试版'}}</button>
          </div>
        </div>
        <div class="line"><strong>每天自动检查</strong><button role="switch" aria-label="每天自动检查" :aria-checked="updates.auto" @click="updates.auto=!updates.auto"/></div>
        <div class="line"><div><strong>后台下载</strong><p>仅在自动检查时下载，安装前仍需确认。</p></div>
          <button role="switch" aria-label="后台下载" :disabled="!updates.auto" :aria-checked="updates.download&&updates.auto" @click="updates.download=!updates.download"/>
        </div>
      </div>
    </div>
    <dialog ref="all" aria-label="批量更新">
      <h2>更新 {{queue.length}} 个组件</h2>
      <p>先下载并校验所有安装包，再依次安装。失败时停止，已完成的插件可以逐项回滚。</p>
      <div class="line" v-for="row in queue" :key="row.id"><strong>{{row.name}}</strong><span>v{{row.version}} → v{{row.target}}</span></div>
      <p v-if="queue.some(row=>row.id==='toolbox')">最后更新主程序并自动重启。请保存工作，断开隧道和相机，停止定时监测。</p>
      <footer><button autofocus @click="all?.close()">取消</button>
        <button class="primary" data-batch-confirm :disabled="!!updates.pending" @click="all?.close();updates.batch(queue)">确认全部更新</button>
      </footer>
    </dialog>
    <dialog ref="dialog" aria-labelledby="update-title">
      <template v-if="choice">
        <h2 id="update-title">{{actions[choice.action]}} {{choice.row.name}}</h2>
        <p v-if="choice.action==='remove'">卸载会移除已下载的插件版本并保留用户数据。稍后可恢复随附版本。</p>
        <p v-else-if="choice.action==='restore'">重新安装随附的 v{{choice.row.version}}，保留原有设置。</p>
        <p v-else-if="choice.row.id==='toolbox'">{{actions[choice.action]}}到 v{{choice.action==='rollback'?choice.row.previous:choice.row.target}} 后将重启 Toolbox。请先保存工作并结束正在运行的任务。</p>
        <p v-else>将从 v{{choice.row.version}} 切换到 v{{choice.action==='rollback'?choice.row.previous:choice.row.target}}，并重新加载插件工作区。请先结束相关连接和任务。</p>
        <footer><button autofocus @click="dialog?.close()">取消</button>
          <button :class="choice.action==='remove'?'danger':'primary'" data-confirm :disabled="!!updates.pending" @click="confirm">确认{{actions[choice.action]}}</button>
        </footer>
      </template>
    </dialog>
  </section>
</template>
<style scoped>
.canvas{max-width:1050px}
.card{padding:0 22px;margin-top:14px}
article,.line{display:flex;gap:15px;align-items:center;padding:17px 0}
article+article,.line+.line{border-top:1px solid var(--border)}
.description{flex:1;overflow-wrap:anywhere}
small{margin-left:9px;color:var(--muted)}
b,.hint a,[role=status]{color:var(--accent)}
.hint{display:flex;align-items:center;flex-wrap:wrap;gap:6px;margin:10px 0 24px}
.actions{gap:6px;flex-wrap:wrap;justify-content:flex-end;max-width:48%;font-size:13px}
.error{color:var(--danger);overflow-wrap:anywhere}
dialog p{margin:14px 0 20px}
dialog footer{justify-content:flex-end}
</style>
