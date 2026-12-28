import {defineAsyncComponent} from 'vue'
import {Stethoscope} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'
export default {icon:Stethoscope,page:defineAsyncComponent(()=>import('./Workspace.vue')),widgets:[]} satisfies PluginUI
