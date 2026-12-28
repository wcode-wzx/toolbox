import {effectScope, ref, shallowRef, watch} from 'vue'
import {runtime} from './activity'

// One read per plugin, even when several cards display the same snapshot.
// Home passes visibility for both the route and the desktop window.
export function createWidgetSource<T>(id:string, read:()=>Promise<T>, interval:number | ((value:T)=>number)) {
  const summary = shallowRef<T>()
  const failure = ref('')
  let readers = 0, generation = 0, timer:number
  let scope: ReturnType<typeof effectScope> | undefined
  let reading = 0, dirty = false

  function invalidate() {
    if (reading === generation) {
      dirty = true
      return
    }
    if (dirty) return
    dirty = true
    clearTimeout(timer)
    const ticket = generation
    timer = window.setTimeout(() => update(ticket), 150)
  }

  async function update(ticket:number) {
    if (ticket !== generation) return
    reading = ticket
    dirty = false
    let delay = 5000
    try {
      const value = await read()
      if (ticket !== generation) return
      summary.value = value
      failure.value = ''
      delay = typeof interval === 'number' ? interval : interval(value)
    } catch (e) {
      if (ticket !== generation) return
      failure.value = String(e)
    }
    reading = 0
    if (dirty) delay = 150
    if (delay > 0) timer = window.setTimeout(() => update(ticket), delay)
  }

  return function useSummary(props:{visible:boolean, started:boolean}) {
    watch(() => props.visible && props.started, (active, _, cleanup) => {
      if (!active) return
      if (++readers === 1) {
        update(++generation)
        // Owned by the reader group, even if the first card is removed.
        scope = effectScope(true)
        scope.run(() => watch(() => runtime[id], invalidate))
      }
      cleanup(() => {
        if (--readers) return
        scope?.stop()
        generation++
        clearTimeout(timer)
        summary.value = undefined
        failure.value = ''
      })
    }, {immediate:true})
    return {summary, failure}
  }
}
