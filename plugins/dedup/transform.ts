// A trailing newline terminates the final line. It is not an extra blank line.
export function process(input: string): string {
  const text = input.replaceAll("\r\n", "\n").replaceAll("\r", "\n")
  const trailing = text.endsWith("\n")
  const lines = text.split("\n")
  const seen = new Set<string>()
  const kept = new Array<string>()
  const count = lines.length - (trailing ? 1 : 0)
  for (let i = 0; i < count; i++) {
    const line = lines[i]
    if (!seen.has(line)) {
      seen.add(line)
      kept.push(line)
    }
  }
  return kept.join("\n") + (trailing ? "\n" : "")
}
