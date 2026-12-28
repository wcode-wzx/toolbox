import { defineAsyncComponent } from 'vue'
import { Activity, Network, Waypoints } from 'lucide-vue-next'
import type { PluginUI } from '../../src/api'

const component = defineAsyncComponent(() => import('./Overview.vue'))
export default {
  icon: Waypoints,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: [
    {id:'connections', name:'隧道连接', icon:Network, component},
    {id:'traffic', name:'实时流量', icon:Activity, component},
  ],
} satisfies PluginUI
