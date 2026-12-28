import type { Component } from 'vue'

export interface Plugin {
  id: string
  name: string
  description: string
  version: string
  entry: string | null
  platforms: string[]
  capabilities: string[]
  background: boolean
  available: boolean
  enabled: boolean
  startup: boolean
  started: boolean
  error: string | null
}

export interface PluginUI {
  icon: Component
  page: Component
  widgets: {id: string, name: string, icon: Component, component: Component}[]
}

type Params = Record<string, unknown>
declare global {
  interface Window {
    __TAURI__?: {
      core: {invoke<T>(command: string, params?: Params): Promise<T>}
      event: {listen<T>(event: string, callback: (e: {payload: T}) => void): Promise<() => void>}
    }
  }
}

export function createApi(id: string) {
  return async <T = void>(command: string, params?: Params) => {
    if (!window.__TAURI__) throw new Error('请在 Toolbox 桌面应用中打开此页面')
    return window.__TAURI__.core.invoke<T>(id + '_' + command, params)
  }
}
export const host = createApi('host')
