// Shared executable functions. Only fixed-size headers are interpreted.
macro_rules! codec {
    ($emit:ident) => {
        $emit! {
            fn counter(seq:u64) -> (out:[u8;8])
            [(((((((out[0] * 256 + out[1]) * 256 + out[2]) * 256 + out[3]) * 256 + out[4]) * 256 + out[5]) * 256 + out[6]) * 256 + out[7]) == seq]
            {
                let b7 = (seq % 256) as u8;
                let seq = seq / 256;
                let b6 = (seq % 256) as u8;
                let seq = seq / 256;
                let b5 = (seq % 256) as u8;
                let seq = seq / 256;
                let b4 = (seq % 256) as u8;
                let seq = seq / 256;
                let b3 = (seq % 256) as u8;
                let seq = seq / 256;
                let b2 = (seq % 256) as u8;
                let seq = seq / 256;
                let b1 = (seq % 256) as u8;
                let seq = seq / 256;
                [seq as u8, b1, b2, b3, b4, b5, b6, b7]
            }

            fn parse_counter(bytes:[u8;8]) -> (seq:u64)
            [seq == (((((((bytes[0] * 256 + bytes[1]) * 256 + bytes[2]) * 256 + bytes[3]) * 256 + bytes[4]) * 256 + bytes[5]) * 256 + bytes[6]) * 256 + bytes[7])]
            {
                let x = bytes[0] as u64;
                let x = x * 256 + bytes[1] as u64;
                let x = x * 256 + bytes[2] as u64;
                let x = x * 256 + bytes[3] as u64;
                let x = x * 256 + bytes[4] as u64;
                let x = x * 256 + bytes[5] as u64;
                let x = x * 256 + bytes[6] as u64;
                let x = x * 256 + bytes[7] as u64;
                x
            }

            fn shape(kind:u8, n:usize) -> (ok:bool)
            [ok <==> ((kind == 1 && n == 1248) || (kind == 2 && n == 1152)
                || ((kind == 3 || kind == 4) && n == 32)
                || (kind == 5 && 1 <= n <= 16384) || (kind == 6 && n == 0)),
             ok ==> n <= 16384 && n + (if kind <= 4 { 3int } else { 27int }) <= 16411]
            {
                match kind {
                    1 => n == 1248,
                    2 => n == 1152,
                    3 | 4 => n == 32,
                    5 => n > 0 && n <= 16384,
                    6 => n == 0,
                    _ => false,
                }
            }

            fn prefix(kind:u8, n:usize) -> (out:Option<[u8;3]>)
            [out.is_some() <==> ((kind == 1 && n == 1248) || (kind == 2 && n == 1152)
                || ((kind == 3 || kind == 4) && n == 32)
                || (kind == 5 && 1 <= n <= 16384) || (kind == 6 && n == 0)),
             out.is_some() ==> out.unwrap()[0] == kind &&
                out.unwrap()[1] * 256 + out.unwrap()[2] == n]
            {
                if !shape(kind,n) { return None; }
                Some([kind, (n / 256) as u8, (n % 256) as u8])
            }

            fn parse_prefix(bytes:[u8;3]) -> (out:Option<(u8,usize)>)
            [out.is_some() <==> ({
                let kind = bytes[0];
                let n = bytes[1] * 256 + bytes[2];
                (kind == 1 && n == 1248) || (kind == 2 && n == 1152)
                || ((kind == 3 || kind == 4) && n == 32)
                || (kind == 5 && 1 <= n <= 16384) || (kind == 6 && n == 0)
            }),
             out.is_some() ==> out.unwrap().0 == bytes[0] && out.unwrap().1 <= 16384 &&
                out.unwrap().1 == bytes[1] * 256 + bytes[2]]
            {
                let n = bytes[1] as usize * 256 + bytes[2] as usize;
                if shape(bytes[0], n) { Some((bytes[0], n)) } else { None }
            }
        }
    };
}
