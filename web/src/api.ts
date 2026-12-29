import { reactive, type Component } from 'vue'

export interface RuntimeStatus {
  state: 'idle' | 'running' | 'busy' | 'error'
  detail?: string
}

interface Metrics {calls:number, pending:number, failures:number, elapsed:number}
export const metrics = reactive<Record<string, Metrics>>({})

export interface Plugin {
  id: string
  name: string
  description: string
  version: string
  entry: string | null
  external?: boolean
  optional?: boolean
  platforms: string[]
  capabilities: string[]
  background: boolean
  available: boolean
  enabled: boolean
  startup: boolean
  started: boolean
  status?: RuntimeStatus | null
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
    metrics[id] ??= {calls:0,pending:0,failures:0,elapsed:0}
    const stats = metrics[id]
    const start = performance.now()
    stats.pending++
    try { return await window.__TAURI__.core.invoke<T>(id + '_' + command, params) }
    catch (error) { stats.failures++; throw error }
    finally {
      stats.pending--
      stats.calls++
      stats.elapsed += performance.now() - start
    }
  }
}
export const host = createApi('host')
