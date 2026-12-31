use delivery_control::*;
use std::{env, fs, path::Path, process::Command};

fn receive(r: &mut Receiver, dir: &Path, key: u8, e: u64, s: u64, n: u64) -> bool {
    r.check(Some(dir), key, &wrap(key, e, s, n, &[0; 24]))
        .unwrap()
        .is_some()
}

#[test]
fn crash_child() {
    let Some(path) = env::var_os("RUIX_DELIVERY_CHILD") else {
        return;
    };
    let dir = Path::new(&path);
    let mut r = Receiver::new(Grant::load(dir).unwrap());
    assert!(receive(&mut r, dir, 10, 1, 9, 1));
    std::process::exit(42);
}

#[test]
fn restart_rotation_and_reordering() {
    let dir = env::temp_dir().join(format!("ruix-delivery-{}", std::process::id()));
    Grant::provision(&dir).unwrap();
    let reload = || Receiver::new(Grant::load(&dir).unwrap());
    let code = Command::new(env::current_exe().unwrap())
        .args(["--exact", "crash_child"])
        .env("RUIX_DELIVERY_CHILD", &dir)
        .status()
        .unwrap();
    assert_eq!(code.code(), Some(42));
    let mut r = reload();
    assert!(!receive(&mut r, &dir, 10, 1, 9, 2));
    assert!(!receive(&mut r, &dir, 10, 1, 8, u64::MAX));
    assert!(
        r.check(Some(&dir), 10, &wrap(77, 1, 99, 1, &[0; 24]))
            .unwrap()
            .is_none()
    );
    assert_eq!(Grant::load(&dir).unwrap().floor, 9);
    for (n, accept) in [
        (0, false),
        (70, true),
        (7, true),
        (7, false),
        (6, false),
        (71, true),
        (7, false),
        (u64::MAX, true),
        (u64::MAX, false),
    ] {
        assert_eq!(receive(&mut r, &dir, 10, 1, 10, n), accept);
    }
    assert!(Grant::rotate(&dir).is_err());
    r.revoke(&dir).unwrap();
    assert!(!receive(&mut r, &dir, 10, 1, 11, 1));
    assert!(!receive(&mut reload(), &dir, 10, 1, 11, 1));
    Grant::rotate(&dir).unwrap();
    let mut r = reload();
    assert!(!receive(&mut r, &dir, 10, 1, 99, 1));
    assert!(
        r.check(Some(&dir), 20, &wrap(10, 2, 1, 1, &[0; 24]))
            .unwrap()
            .is_none()
    );
    assert!(receive(&mut r, &dir, 20, 2, 1, 1));
    fs::create_dir(dir.join("pending")).unwrap();
    assert!(
        reload()
            .check(Some(&dir), 20, &wrap(20, 2, 2, 1, &[0; 24]))
            .is_err()
    );
    assert_eq!(Grant::load(&dir).unwrap().floor, 1);
    let mut damaged = fs::read(dir.join("grant")).unwrap();
    damaged[15] ^= 1;
    fs::write(dir.join("grant"), damaged).unwrap();
    assert!(Grant::load(&dir).is_err());
    fs::write(dir.join("grant"), [1]).unwrap();
    assert!(Grant::load(&dir).is_err());
    fs::remove_dir_all(&dir).unwrap();
    assert!(Grant::load(&dir).is_err());
}

#[test]
fn window_matches_history() {
    let mut rx = Receiver::client(1, 1);
    let mut history = std::collections::BTreeSet::new();
    let mut high = 0u64;
    for base in 1..=200u64 {
        for n in [base + 64, base, base + 1, base + 63, base + 64, base + 30] {
            let expect = n + 64 > high && history.insert(n);
            let accepted = rx
                .check(None, 11, &wrap(11, 1, 1, n, &[0; 24]))
                .unwrap()
                .is_some();
            assert_eq!(accepted, expect);
            high = high.max(n);
        }
    }
}

#[test]
fn sender_reserves_before_use() {
    let dir = env::temp_dir().join(format!("ruix-sender-{}", std::process::id()));
    Grant::provision(&dir).unwrap();
    assert_eq!(Grant::reserve(&dir).unwrap(), 1);
    assert_eq!(Grant::reserve(&dir).unwrap(), 2);
    let mut rx = Receiver::new(Grant::load(&dir).unwrap());
    rx.revoke(&dir).unwrap();
    assert!(Grant::reserve(&dir).is_err());
    fs::remove_dir_all(&dir).unwrap();
}
