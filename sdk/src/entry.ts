// The compiler resolves this import relative to the selected plugin's source directory.
import { process } from './transform'

export function alloc(len: i32): i32 {
  if (len < 0 || len > 262144) unreachable()
  return changetype<i32>(new ArrayBuffer(len))
}

export function transform(ptr: i32, len: i32): i64 {
  const input = String.UTF8.decodeUnsafe(<usize>ptr, <usize>len)
  const bytes = String.UTF8.encode(process(input))
  return (<i64>bytes.byteLength << 32) | <i64>changetype<usize>(bytes)
}
