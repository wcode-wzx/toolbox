import {createApp} from 'vue'
import View from './View.vue'
import '../../src/theme.css'
import './style.css'
import Panel from './Panel.vue'
import {attach} from './port'

function connect(e:MessageEvent){
  if(e.source!==parent || !e.ports[0] || !['workspace','panel','widget'].includes(e.data?.view))return
  window.removeEventListener('message',connect)
  document.documentElement.dataset.theme=e.data.theme
  attach(e.ports[0])
  if(e.data.view==='panel'){
    document.documentElement.classList.add('clip-panel')
    createApp(Panel,{appearance:e.data.appearance}).mount('#app')
  }else createApp(View,{view:e.data.view}).mount('#app')
}
window.addEventListener('message',connect)
parent.postMessage('toolbox:ready','*')
