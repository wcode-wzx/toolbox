import {ref, shallowRef, watch} from 'vue'

// One read per plugin, even when several cards display the same snapshot.
// Home passes visibility for both the route and the desktop window.
export function createWidgetSource<T>(read:()=>Promise<T>, interval:number | ((value:T)=>number)) {
  const summary = shallowRef<T>()
  const failure = ref('')
  let readers = 0, generation = 0, timer:number

  async function update(ticket:number) {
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
    if (delay > 0) timer = window.setTimeout(() => update(ticket), delay)
  }

  return function useSummary(props:{visible:boolean, started:boolean}) {
    watch(() => props.visible && props.started, (active, _, cleanup) => {
      if (!active) return
      if (++readers === 1) update(++generation)
      cleanup(() => {
        if (--readers) return
        generation++
        clearTimeout(timer)
        summary.value = undefined
        failure.value = ''
      })
    }, {immediate:true})
    return {summary, failure}
  }
}
