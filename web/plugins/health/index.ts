import {defineAsyncComponent} from 'vue'
import {Stethoscope, Activity} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'

export default {
  icon: Stethoscope,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: [{id:'summary', name:'网络体检', icon:Activity, component:defineAsyncComponent(() => import('./Overview.vue'))}],
} satisfies PluginUI
