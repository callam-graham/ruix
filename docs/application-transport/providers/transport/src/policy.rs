// One direction, cumulative ACK = next missing chunk.
macro_rules! ordered_policy {
    ($emit:ident) => {
        $emit! {
            fn issue(base:u64,next:u64,window:u64)->(out:u64)
            [base<=next && next<=4294967296 && next-base<=64 && 1<=window<=64]
            [next<=out<=4294967296, out-base<=64,
             out==next+1 <==> (next<4294967296 && next-base<window),
             out==next || out==next+1]
            {
                if next<4294967296 && next-base<window {next+1}else{next}
            }

            fn valid_ack(base:u64,next:u64,ack:u64,span:u64)->(ok:bool)
            [base<=next]
            [ok <==> (base<=ack<=next && span<=64 && ack+span<=next)]
            {
                base<=ack && ack<=next && span<=64 && span<=next-ack
            }

            fn acknowledge(base:u64,next:u64,ack:u64,valid:bool)->(out:u64)
            [base<=next]
            [base<=out<=next, out>base <==> (valid && base<ack<=next), out>base ==> out==ack]
            {
                if valid && ack>base && ack<=next {ack}else{base}
            }

            fn buffer(base:u64,n:u64,width:u64,empty:bool,valid:bool)->(ok:bool)
            [1<=width<=64]
            [ok <==> (valid && empty && base<=n<base+width && n<4294967296)]
            {
                valid && empty && n>=base && n-base<width && n<4294967296
            }

            fn ring_index(n:u64)->(out:usize)
            [true]
            [out < 64, out == n % 64]
            {
                (n % 64) as usize
            }

            fn report_slot(base:u64,offset:u64,tag:Option<u64>)->(allowed:bool)
            [base<=4294967296,1<=offset<64]
            [allowed <==> (base+offset<4294967296 && tag==Some((base+offset) as u64))]
            {
                if let Some(n)=tag {
                    n<4294967296 && n==base+offset
                } else {false}
            }

            fn release(base:u64,head:Option<u64>)->(out:u64)
            [base<=4294967296]
            [base<=out<=4294967296, out==base || out==base+1,
             out>base <==> (base<4294967296 && head==Some(base))]
            {
                if let Some(n)=head {
                    if base<4294967296 && n==base {return base+1;}
                }
                base
            }

            fn timeout(retries:u64)->(ms:Option<u64>)
            [true]
            [ms.is_some() <==> retries<5, ms.is_some() ==> 200<=ms.unwrap()<=6400]
            {
                match retries {0=>Some(200),1=>Some(400),2=>Some(800),3=>Some(1600),4=>Some(3200),_=>None}
            }

            fn limit_growth(old:u64,proposed:u64,rounds:u8)->(out:u64)
            [1<=old<=64 && 1<=proposed<=64]
            [1<=out<=proposed, rounds>0 ==> out<=old+1,
             rounds==0 || proposed<=old+1 ==> out==proposed]
            {
                if rounds>0 && proposed>old+1 {old+1}else{proposed}
            }

            // During recovery allow one extra chunk every second round.
            fn guarded_growth(old:u64,proposed:u64,rounds:u8)->(out:u64)
            [1<=old<=64 && 1<=proposed<=64]
            [1<=out<=proposed, rounds>0 ==> out<=old+1,
             rounds%2==1 ==> out<=old,
             rounds==0 || proposed<=old ==> out==proposed]
            {
                if rounds%2==1 && proposed>old {old}
                else {limit_growth(old,proposed,rounds)}
            }

            fn repair(index:u64,later:u64,received:bool,retries:u32,expired:bool,selective:bool)->(ok:bool)
            [true]
            [ok <==> (!received && ((index==0 && expired) ||
                ((index==0 || selective) && retries==0 && later>=3)))]
            {
                !received && ((index==0 && expired) ||
                    ((index==0 || selective) && retries==0 && later>=3))
            }

            // Cut once for the current flight, then again on a repeated loss.
            fn loss_window(window:u64,base:u64,end:u64,repeated:bool)->(out:u64)
            [1<=window<=64]
            [1<=out<=window,
             base<end && !repeated ==> out==window,
             (base>=end || repeated) && window>1 ==> out==window/2]
            {
                if base<end && !repeated {window}
                else if window>1 {window/2}else{1}
            }

            fn adapt(window:u64,high:bool,rising:bool,recovering:bool)->(out:u64)
            [1<=window<=64]
            [1<=out<=64,
             recovering ==> out==window,
             !recovering && high && rising ==> (out<=window && (window>1 ==> out<window)),
             !recovering && !(high && rising) && window<64 ==> out>window,
             !recovering && high && !rising ==> window<=out<=window+2]
            {
                if recovering {return window;}
                if high && rising {return congested(window);}
                let step=if high {2}else{1+window/2};
                if window+step>64 {64}else{window+step}
            }

            // 0 wait, 1 issue the close, 2 retry, 3 linger, 4 retire, 5 abort.
            fn shutdown(drained:bool,closing:bool,closed:bool,elapsed:u64)->(out:u8)
            [true]
            [out<=5,
             out==1 <==> (drained && !closing && !closed),
             out==2 <==> (closing && !closed && elapsed<5000),
             out==4 <==> (closed && elapsed>=1100),
             out==5 <==> (closing && !closed && elapsed>=5000),
             closed ==> out==3 || out==4]
            {
                if closed {if elapsed>=1100 {4}else{3}}
                else if closing {if elapsed>=5000 {5}else{2}}
                else if drained {1}else{0}
            }

            fn congested(window:u64)->(out:u64)
            [1<=window<=64]
            [1<=out<=window, window>1 ==> out<window]
            {
                if window==1 {1}else{window*7/8}
            }

            fn control_action(matching:bool,delivered:bool,expected:bool)->(action:u8)
            [true]
            [action<=2, action==1 <==> (!delivered && expected),
             action==2 <==> (delivered && matching)]
            {
                if delivered {if matching {2}else{0}}
                else if expected {1}else{0}
            }

            fn retry_control(attempts:u8,elapsed:u64)->(allowed:bool)
            [true]
            [allowed <==> (attempts<4 && elapsed<5000)]
            {
                attempts<4 && elapsed<5000
            }

            fn pace(window:u64,rtt_us:u64)->(out:u64)
            [1<=window<=64 && rtt_us<=3200000]
            [100<=out<=3200000, out>=rtt_us/window]
            {
                let interval=rtt_us/window;
                if interval<100 {100}else{interval}
            }

            fn resize(window:u64,loss:bool)->(out:u64)
            [1<=window<=64]
            [1<=out<=64, loss ==> out<=window, !loss ==> out>=window]
            {
                if loss {if window>1 {window/2}else{1}}
                else if window<64 {window+1}else{window}
            }
        }
    };
}
