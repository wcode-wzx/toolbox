import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  build: {
    target: 'safari14', cssTarget: 'safari14',
    rollupOptions: {input: ['index.html','panel.html']},
  },
})
