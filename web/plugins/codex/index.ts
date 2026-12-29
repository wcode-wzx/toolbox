import {defineAsyncComponent} from 'vue'
import ChatGPTIcon from './ChatGPTIcon.vue'
import type {PluginUI} from '../../src/api'

export default {
  icon:ChatGPTIcon,
  page:defineAsyncComponent(()=>import('./Workspace.vue')),
  widgets:[{id:'summary',name:'账号概览',icon:ChatGPTIcon,component:defineAsyncComponent(()=>import('./Overview.vue'))}],
} satisfies PluginUI
