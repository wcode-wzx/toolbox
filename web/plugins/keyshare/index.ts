import {defineAsyncComponent} from 'vue'
import {Keyboard} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'

export default {
  icon: Keyboard,
  page: defineAsyncComponent(() => import('./Workspace.vue')),
  widgets: []
} satisfies PluginUI
