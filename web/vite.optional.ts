import {defineConfig} from 'vite'
import vue from '@vitejs/plugin-vue'
export default defineConfig({
  plugins:[vue()],
  build:{
    outDir:'../target/clipboard-ui',emptyOutDir:true,target:'safari15',cssTarget:'safari15',
    lib:{entry:'optional/clipboard/main.ts',formats:['iife'],name:'ClipFlow',fileName:()=> 'main.js',cssFileName:'style'},
  },
  define:{'process.env.NODE_ENV':JSON.stringify('production')},
})
