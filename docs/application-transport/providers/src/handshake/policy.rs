// The Rust harness strips bracketed Verus contracts.
macro_rules! datagram_policy {
    ($emit:ident) => {
        $emit! {
            fn fragment(size:usize, consumed:u64, n:u64, packet:usize) -> (r:Option<usize>)
            [r.is_some() <==> (1 <= size <= 16411 && consumed < n <= 4294967296 &&
                (n-consumed-1)*1126 < size &&
                packet == 74 + if size >= (n-consumed)*1126 {1126int} else {size-(n-consumed-1)*1126}),
             r.is_some() ==> r.unwrap() < 15 && r.unwrap() + consumed + 1 == n && 75 <= packet <= 1200]
            {
                if size==0 || size>16411 || n<=consumed || n>4294967296 || n-consumed>15 {return None;}
                let index=(n-consumed-1) as usize;
                let offset=index*1126;
                if offset>=size {return None;}
                let left=size-offset;
                let expected=if left>1126 {1126usize}else{left};
                if packet==expected+74 {Some(index)}else{None}
            }

            fn replay(auth:bool, bound:bool, high:u64, seen:u64, n:u64) -> (r:(bool,u64,u64))
            [r.0 <==> (auth && bound && seen < n && n+64 > high),
             r.0 ==> r.2 == n && r.2 > seen && r.1 == (if high>n {high}else{n}),
             !r.0 ==> r.1==high && r.2==seen]
            {
                if accept(auth,bound,high,seen,n) {
                    (true,if high>n {high}else{n},n)
                }else{(false,high,seen)}
            }

            fn credit(old:u64, bytes:u64, sending:bool, confirmed:bool) -> (r:Option<u64>)
            [r.is_some() <==> (confirmed || (if sending {bytes<=old}else{old+bytes<=18446744073709551615})),
             r.is_some() ==> (if confirmed {r.unwrap()==old} else if sending {r.unwrap()+bytes==old}
                 else {r.unwrap()==old+bytes})]
            {
                if confirmed {Some(old)}
                else if sending {if old<bytes {None}else{Some(old-bytes)}}
                else if bytes>u64::MAX-old {None}else{Some(old+bytes)}
            }

            fn recover(local:u64,witness:u64) -> (r:Option<u64>)
            [r.is_some() <==> (local==witness), r.is_some() ==> r.unwrap()==witness]
            { if local==witness {Some(local)}else{None} }

            fn advance_floor(old:u64,next:u64) -> (r:bool)
            [r <==> (old<next), r ==> next!=0 && old<18446744073709551615]
            {next>old}
        }
    };
}
