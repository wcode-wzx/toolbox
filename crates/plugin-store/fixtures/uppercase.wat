;; Minimal UTF-8 text tool. Uppercase ASCII letters and preserve all other bytes.
(module
  (memory (export "memory") 4)
  (func (export "alloc") (param i32) (result i32) i32.const 0)
  (func (export "transform") (param $ptr i32) (param $len i32) (result i64)
    (local $i i32) (local $byte i32)
    (local.set $i (local.get $ptr))
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $i) (i32.add (local.get $ptr) (local.get $len))))
        (local.set $byte (i32.load8_u (local.get $i)))
        (if (i32.lt_u (i32.sub (local.get $byte) (i32.const 97)) (i32.const 26))
          (then (i32.store8 (local.get $i) (i32.sub (local.get $byte) (i32.const 32)))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $next)))
    (i64.or (i64.shl (i64.extend_i32_u (local.get $len)) (i64.const 32))
            (i64.extend_i32_u (local.get $ptr)))))
