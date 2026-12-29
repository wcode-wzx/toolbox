import {createApp} from 'vue'
import View from './View.vue'
import '../../src/theme.css'
import './style.css'
import {attach} from './port'

function connect(e:MessageEvent){
  if(e.source!==parent || !e.ports[0] || !['workspace','panel','widget'].includes(e.data?.view))return
  window.removeEventListener('message',connect)
  document.documentElement.dataset.theme=e.data.theme
  attach(e.ports[0])
  createApp(View,{view:e.data.view}).mount('#app')
}
window.addEventListener('message',connect)
parent.postMessage('toolbox:ready','*')
