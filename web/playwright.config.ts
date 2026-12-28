import { defineConfig } from '@playwright/test'
export default defineConfig({
  testDir: './tests',
  timeout: 15000,
  use: {
    baseURL: 'http://127.0.0.1:4187',
    viewport: {width:1280, height:820},
    launchOptions: {executablePath: process.env.TOOLBOX_CHROMIUM},
  },
  webServer: {
    command: 'vite preview --host 127.0.0.1 --port 4187 --strictPort',
    url: 'http://127.0.0.1:4187',
    timeout: 15000,
  },
})
