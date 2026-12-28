import { createApp } from 'vue'
import { createPinia } from 'pinia'
import { createRouter, createWebHashHistory } from 'vue-router'
import App from './App.vue'
import { useToolbox } from './store'
import './theme.css'

const app = createApp(App)
app.use(createPinia())
const store = useToolbox()
const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path:'/', name:'home', component: () => import('./Home.vue') },
    { path:'/plugin/:id', name:'plugin', component: () => import('./WorkspaceHost.vue') },
    { path:'/:other(.*)', redirect:'/' },
  ],
})
router.beforeEach(async to => {
  if (to.name === 'plugin' && !await store.open(String(to.params.id))) return '/'
})
store.load().then(() => app.use(router).mount('#toolbox'))
