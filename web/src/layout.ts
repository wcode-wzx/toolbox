interface Layout {
  order: string[]
  unpinned: string[]
  widgets: string[]
  wide: string[]
  theme: 'light' | 'dark' | 'system'
}

export const layoutKey = 'toolbox.layout.v1'
export function readLayout(): Layout {
  const defaults: Layout = {order:[], unpinned:[], widgets:[], wide:[], theme:'system'}
  try {
    const saved = JSON.parse(localStorage.getItem(layoutKey) || '{}')
    for (const name of ['order','unpinned','widgets','wide'] as const) {
      if (Array.isArray(saved[name])) defaults[name] = [...new Set<string>(saved[name].filter((v: unknown) => typeof v === 'string'))]
    }
    if (['system','light','dark'].includes(saved.theme)) defaults.theme = saved.theme
  } catch { /* Fall back to the defaults on corrupt local preferences. */ }
  return defaults
}
