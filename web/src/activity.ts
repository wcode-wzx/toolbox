import {computed, inject, onBeforeUnmount, shallowReactive, shallowRef, watch, type InjectionKey, type Ref} from 'vue'
import type {RuntimeStatus} from './api'

export const sleepingKey: InjectionKey<Readonly<Ref<boolean>>> = Symbol('workspaceSleeping')
export const useSleeping = () => inject(sleepingKey, shallowRef(false))

// Keep references stable across events for other plugins.
export const runtime = shallowReactive<Record<string, RuntimeStatus>>({})
export function applyStatus(snapshot: Record<string, RuntimeStatus>) {
  for (const id of Object.keys(runtime)) if (!snapshot[id]) delete runtime[id]
  for (const [id, value] of Object.entries(snapshot)) {
    const old = runtime[id]
    if (old?.state !== value.state || old.detail !== value.detail) runtime[id] = value
  }
}

interface Task {
  label: string
  percent?: number
  cancel?: () => Promise<unknown>
}
const local = shallowReactive<Record<string, Task>>({})
export function useTask(id: string, read: () => Task | undefined) {
  watch(read, task => {
    if (task) local[id] = task
    else delete local[id]
  }, {immediate:true})
  onBeforeUnmount(() => { delete local[id] })
}

// One active operation per runtime. Never retain request data, error text or callbacks in history.
export const tasks = computed(() => {
  const result: Record<string, Task> = {...local}
  for (const [id, status] of Object.entries(runtime)) {
    if (status.state === 'busy' && !result[id]) result[id] = {label:status.detail || '正在执行'}
  }
  return result
})
export const history = shallowRef<{id:string, start:number, end:number}[]>([])
const starts = new Map<string,number>()
watch(tasks, current => {
  const now = Date.now()
  for (const id of Object.keys(current)) if (!starts.has(id)) starts.set(id,now)
  for (const [id,start] of starts) {
    if (current[id]) continue
    starts.delete(id)
    history.value = [{id,start,end:now}, ...history.value.slice(0,49)]
  }
})
