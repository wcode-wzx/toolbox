import {defineAsyncComponent} from 'vue'
import {Camera} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'

export default {
  icon: Camera,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: [{id:'camera', name:'相机状态', icon:Camera, component:defineAsyncComponent(() => import('./Overview.vue'))}],
} satisfies PluginUI
