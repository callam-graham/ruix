// The Rust harness strips the bracketed contracts. Verus checks these bodies.
macro_rules! draft_limits {
    ($emit:ident) => {
        $emit! {
            fn timely(now:u64, seen:u64, progress:u64, established:bool, closing:bool, since:u64) -> (ok:bool)
            [ok <==> (progress <= seen <= now && now < 3600000
                && (if established { now - progress < 60000 } else { now < 10000 })
                && (!closing || (since <= seen && now - since < 5000)))]
            {
                progress <= seen && seen <= now && now < 3_600_000
                    && (if established { now - progress < 60_000 } else { now < 10_000 })
                    && (!closing || (since <= seen && now - since < 5_000))
            }

            fn fits(seq:u64, used:u64, len:u64, close:bool) -> (ok:bool)
            [ok <==> (used + len <= 8589934592 && (if close {
                len == 0 && seq < 1048576
            } else { 1 <= len <= 16384 && seq < 1048575 }))]
            {
                used <= 8_589_934_592 && len <= 8_589_934_592 - used
                    && (if close { len == 0 && seq < 1_048_576 }
                        else { len > 0 && len <= 16_384 && seq < 1_048_575 })
            }

            fn room(queued:u64, held:u64, extra:u64) -> (ok:bool)
            [ok <==> (queued + 1 <= 8 && held + extra <= 1048576)]
            {
                queued < 8 && held <= 1_048_576 && extra <= 1_048_576 - held
            }

            fn packet(count:u64, turn:u64, incoming:bool) -> (ok:bool)
            [ok <==> (count + 1 <= 4294967296 && (!incoming || turn + 1 <= 64))]
            {
                count < 4_294_967_296 && (!incoming || turn < 64)
            }

            fn available(active:u64, occupied:bool) -> (ok:bool)
            [ok <==> (!occupied && active + 1 <= 32)]
            {
                !occupied && active < 32
            }

            fn flight(done:u8, client:bool, send:bool, kind:u8, len:u64) -> (ok:bool)
            [ok <==> (done < 4 && kind == done + 1
                && send == (client == (kind == 1 || kind == 3))
                && len == (if kind == 1 { 1248nat } else if kind == 2 { 1152 } else { 32 }))]
            {
                done < 4 && kind == done + 1 && send == (client == (done == 0 || done == 2))
                    && len == (if done == 0 { 1248 } else if done == 1 { 1152 } else { 32 })
            }
        }
    };
}
