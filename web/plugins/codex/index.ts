import {defineAsyncComponent} from 'vue'
import {SquareTerminal, Users} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'

export default {
  icon:SquareTerminal,
  page:defineAsyncComponent(()=>import('./Workspace.vue')),
  widgets:[{id:'summary',name:'账号概览',icon:Users,component:defineAsyncComponent(()=>import('./Overview.vue'))}],
} satisfies PluginUI
