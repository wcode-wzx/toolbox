import {ref} from 'vue'

// Move visible keys only. Unpinned or disabled items retain their saved slots.
export function useReorder(order:()=>string[], visible:()=>string[] = order) {
  const source = ref(''), target = ref('')
  function reset() { source.value = target.value = '' }
  function events(id:string) {
    return {
      dragstart(e:DragEvent) {
        if (!e.dataTransfer) return
        e.dataTransfer.clearData()
        e.dataTransfer.setData('text/plain', id)
        e.dataTransfer.effectAllowed = 'move'
        source.value = id
      },
      dragover(e:DragEvent) {
        if (!source.value || source.value===id) return
        e.preventDefault()
        target.value = id
      },
      drop(e:DragEvent) {
        if (!source.value) return
        e.preventDefault()
        const keys = visible().slice()
        const from = keys.indexOf(source.value), to = keys.indexOf(id)
        reset()
        if (from<0 || to<0 || from===to) return
        const slots = new Set(keys)
        keys.splice(to,0,...keys.splice(from,1))
        const saved = order()
        let i = 0
        saved.splice(0,saved.length,...saved.map(key=>slots.has(key)?keys[i++]:key))
      },
      dragend:reset
    }
  }
  return {events, target}
}
