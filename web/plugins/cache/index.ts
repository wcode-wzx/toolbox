import {defineAsyncComponent} from 'vue'
import BroomIcon from './BroomIcon.vue'
import type {PluginUI} from '../../src/api'

export default {
  icon: BroomIcon,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: [{id:'summary', name:'清理概览', icon:BroomIcon, component:defineAsyncComponent(() => import('./Overview.vue'))}],
} satisfies PluginUI
