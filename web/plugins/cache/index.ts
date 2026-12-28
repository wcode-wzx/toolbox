import {defineAsyncComponent} from 'vue'
import {HardDrive} from 'lucide-vue-next'
import type {PluginUI} from '../../src/api'
export default {icon:HardDrive,page:defineAsyncComponent(()=>import('./Workspace.vue')),widgets:[]} satisfies PluginUI
