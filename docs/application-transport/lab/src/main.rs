// Local measurements of published patterns with synthetic keys. No network.
use clatter::{
    crypto::{cipher::ChaChaPoly, hash::Sha512, kem::rust_crypto_ml_kem::MlKem768},
    handshakepattern::{noise_pqik, noise_pqik_psk1, noise_pqin_psk1},
    traits::{Handshaker, Kem},
    PqHandshake,
};
use std::time::Instant;
type Session = PqHandshake<MlKem768, MlKem768, ChaChaPoly, Sha512>;

fn main() {
    let samples = if cfg!(debug_assertions) { 1 } else { 501 };
    for (name, pattern, pinned, psk) in [
        ("PQIK", noise_pqik as fn() -> _, true, false),
        ("PQIKpsk1", noise_pqik_psk1, true, true),
        ("PQINpsk1", noise_pqin_psk1, false, true),
    ] {
        let a = MlKem768::genkey().unwrap();
        let b = MlKem768::genkey().unwrap();
        let mut valid = Vec::new();
        let mut mismatch = Vec::new();
        for i in 0..samples {
            let mut client = Session::new(
                pattern(),
                &[],
                true,
                Some(a.clone()),
                None,
                pinned.then(|| b.public.clone()),
                None,
            )
            .unwrap();
            if psk {
                client.push_psk(&[42; 32]);
            }
            let mut wire = [0; 8192];
            let mut plain = [0; 8192];
            let first = client.write_message(&[], &mut wire).unwrap();
            let read = |key: u8, plain: &mut [u8]| {
                let mut server = Session::new(
                    pattern(),
                    &[],
                    false,
                    pinned.then(|| b.clone()),
                    None,
                    None,
                    None,
                )
                .unwrap();
                if psk {
                    server.push_psk(&[key; 32]);
                }
                let start = Instant::now();
                let result = server.read_message(&wire[..first], plain);
                (server, result, start.elapsed().as_nanos())
            };
            if psk {
                let (_, result, elapsed) = read(43, &mut plain);
                assert!(result.is_err());
                mismatch.push(elapsed);
            }
            let (mut server, result, elapsed) = read(42, &mut plain);
            result.unwrap();
            valid.push(elapsed);
            assert_eq!(server.get_remote_static().unwrap(), a.public);
            let second = server.write_message(&[], &mut wire).unwrap();
            client.read_message(&wire[..second], &mut plain).unwrap();
            assert!(client.is_finished() && server.is_finished());
            let mut client = client.finalize().unwrap();
            let mut server = server.finalize().unwrap();
            let n = client.send(b"test", &mut wire).unwrap();
            let m = server.receive(&wire[..n], &mut plain).unwrap();
            assert_eq!(&plain[..m], b"test");
            let n = server.send(b"reply", &mut wire).unwrap();
            let m = client.receive(&wire[..n], &mut plain).unwrap();
            assert_eq!(&plain[..m], b"reply");
            if i == 0 {
                println!(
                    "{name} first={first} second={second} wrong PSK cases={}",
                    if psk { samples } else { 0 }
                );
            }
        }
        if samples > 1 {
            for (label, times) in [
                ("matching", valid.as_mut_slice()),
                ("mismatch", mismatch.as_mut_slice()),
            ] {
                if !times.is_empty() {
                    times.sort_unstable();
                    println!(
                        "{label} read ns median={} p95={}",
                        times[samples / 2],
                        times[samples * 95 / 100]
                    );
                }
            }
        }
    }
}
