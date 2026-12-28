import {defineAsyncComponent} from 'vue'
import {HardDrive, ChartPie} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'

export default {
  icon: HardDrive,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: [{id:'summary', name:'缓存概览', icon:ChartPie, component:defineAsyncComponent(() => import('./Overview.vue'))}],
} satisfies PluginUI
