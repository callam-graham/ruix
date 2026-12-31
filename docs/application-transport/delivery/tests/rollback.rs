use delivery_control::*;
use std::{env, fs, os::unix::fs::symlink};

#[test]
fn system_switch_restore_and_reenrollment() {
    let root = env::temp_dir().join(format!("ruix-rollback-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let cache = root.join("var/lib/ruix-connect");
    let trusted = root.join("separate-volume");
    fs::create_dir_all(cache.parent().unwrap()).unwrap();
    for path in [&cache, &trusted] {
        Grant::provision(path).unwrap();
    }
    let current = root.join("current-system");
    for generation in ["gen1", "gen2"] {
        fs::create_dir(root.join(generation)).unwrap();
    }
    let select = |generation: &str| {
        let tmp = root.join("next");
        symlink(generation, &tmp).unwrap();
        fs::rename(tmp, &current).unwrap();
    };
    select("gen1");
    assert!(Anchored::start(&trusted, &trusted).is_err());
    assert!(Anchored::recover(&trusted, &trusted).is_err());
    let start = || Anchored::start(&cache, &trusted);
    let p = wrap(10, 1, 1, 1, &[1; 24]);
    let saved = fs::read(cache.join("grant")).unwrap();
    let mut server = start().unwrap();
    assert!(start().is_err());
    assert!(server.check(10, &p).unwrap().is_some());
    drop(server);
    for generation in ["gen2", "gen1"] {
        select(generation);
        assert!(start().unwrap().check(10, &p).unwrap().is_none());
    }
    fs::write(cache.join("grant"), &saved).unwrap();
    assert!(start().is_err());
    assert_eq!(Anchored::recover(&cache, &trusted).unwrap(), 2);
    let mut server = start().unwrap();
    assert!(server.check(10, &p).unwrap().is_none());
    let new = wrap(20, 2, 1, 1, &[2; 24]);
    assert!(server.check(20, &new).unwrap().is_some());
    let before_revoke = fs::read(cache.join("grant")).unwrap();
    server.revoke().unwrap();
    assert!(server.check(20, &new).is_err());
    drop(server);
    fs::write(cache.join("grant"), before_revoke).unwrap();
    assert!(start().is_err());
    assert_eq!(Anchored::recover(&cache, &trusted).unwrap(), 3);
    fs::create_dir(cache.join("pending")).unwrap();
    let mut server = start().unwrap();
    let next = wrap(30, 3, 1, 1, &[3; 24]);
    assert!(server.check(30, &next).is_err());
    assert!(server.check(30, &next).is_err());
    drop(server);
    assert!(start().is_err());
    fs::remove_dir_all(&trusted).unwrap();
    assert!(start().is_err() && Anchored::recover(&cache, &trusted).is_err());
    fs::remove_dir_all(root).unwrap();
}
