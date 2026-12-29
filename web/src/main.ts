import { createApp } from 'vue'
import { createPinia } from 'pinia'
import { createRouter, createWebHashHistory } from 'vue-router'
import App from './App.vue'
import type {RuntimeStatus} from './api'
import { useToolbox } from './store'
import './theme.css'

const app = createApp(App)
app.use(createPinia())
const store = useToolbox()
const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path:'/', name:'home', component: () => import('./Home.vue') },
    { path:'/store', name:'store', component: () => import('./Store.vue') },
    { path:'/updates', name:'updates', component: () => import('./Updates.vue') },
    { path:'/activity', name:'activity', component: () => import('./ActivityCenter.vue') },
    { path:'/plugin/:id', name:'plugin', component: () => import('./WorkspaceHost.vue') },
    { path:'/:other(.*)', redirect:'/' },
  ],
})
router.beforeEach(async (to, from) => {
  if (to.name === 'plugin' && !await store.open(String(to.params.id))) return from.name ? false : '/'
})
// Only mount a workspace when its navigation actually completes.
router.afterEach((to, _, failure) => {
  if (failure || to.name !== 'plugin') return
  const id = String(to.params.id)
  if (!store.loaded.includes(id)) store.loaded.push(id)
})
async function mount() {
  // Subscribe before the initial snapshot so a fast background task cannot be missed.
  const unlisten = await window.__TAURI__?.event.listen<Record<string, RuntimeStatus>>(
    'host:status', event => store.update(event.payload)
  ).catch(() => undefined)
  if (unlisten) app.onUnmount(unlisten)
  await store.load()
  app.use(router).mount('#toolbox')
}
const panel = new URLSearchParams(location.search).get('panel')
if(panel && /^\d+\.\d+\.\d+$/.test(panel)){
  const theme=store.layout.theme
  document.documentElement.dataset.theme=theme==='system'?(matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'):theme
  import('./OptionalView.vue').then(({default:View})=>createApp(View,{panel}).mount('#toolbox'))
}else mount()
