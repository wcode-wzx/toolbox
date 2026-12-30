import {createApp} from 'vue'
import OptionalView from './OptionalView.vue'
import {readLayout} from './layout'
import './theme.css'

// The short-lived panel should not initialize Pinia, the router or built-in plugins.
const params = new URLSearchParams(location.search)
const panel = params.get('panel')
if (panel && /^\d+\.\d+\.\d+$/.test(panel)) {
  const {theme} = readLayout()
  const root = document.documentElement
  root.dataset.theme = theme === 'system' ? (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light') : theme
  root.classList.add('panel-host')
  const appearance = {transparency: Number(params.get('transparency') ?? 16), position: params.get('position') || 'center'}
  createApp(OptionalView, {panel, appearance}).mount('#toolbox')
}
