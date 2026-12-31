// Disposable Linux durability probe. Each worker exits without destructors.
// Never point at a real database. The parent creates a new private directory.
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::Path,
    process::{self, Command},
    time::Instant,
};
use surrealkv::TreeBuilder;
const IDS: TableDefinition<&[u8], u64> = TableDefinition::new("ids");
const N: u64 = 256;
fn key(i: u64) -> [u8; 72] {
    let mut k = [1; 72];
    k[64..].copy_from_slice(&i.to_be_bytes());
    k
}
fn report(engine: &str, mut times: Vec<u128>) {
    times.sort_unstable();
    println!(
        "{engine} {N} individual commits in microseconds, p50 {} p95 {} max {}",
        times[127], times[243], times[255]
    );
}
async fn worker(engine: &str, path: &Path, write: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut times = Vec::new();
    match engine {
        "redb" => {
            let db = if write {
                Database::create(path)?
            } else {
                Database::open(path)?
            };
            if write {
                for i in 0..N {
                    let start = Instant::now();
                    let mut tx = db.begin_write()?;
                    tx.set_durability(redb::Durability::Immediate)?;
                    assert!(tx.open_table(IDS)?.insert(key(i).as_slice(), i)?.is_none());
                    tx.commit()?;
                    times.push(start.elapsed().as_micros());
                }
                report(engine, times);
                process::exit(73);
            }
            let tx = db.begin_read()?;
            let ids = tx.open_table(IDS)?;
            for i in 0..N {
                assert_eq!(ids.get(key(i).as_slice())?.unwrap().value(), i);
            }
        }
        "surrealkv" => {
            let tree = TreeBuilder::new().with_path(path.to_owned()).build()?;
            if write {
                for i in 0..N {
                    let start = Instant::now();
                    let mut tx = tree.begin()?;
                    tx.set_durability(surrealkv::Durability::Immediate);
                    assert!(tx.get(&key(i))?.is_none());
                    tx.set(&key(i), &i.to_be_bytes())?;
                    tx.commit().await?;
                    times.push(start.elapsed().as_micros());
                }
                report(engine, times);
                process::exit(73);
            }
            {
                let tx = tree.begin()?;
                for i in 0..N {
                    assert_eq!(tx.get(&key(i))?.unwrap().as_slice(), i.to_be_bytes());
                }
            }
            tree.close().await?;
        }
        _ => panic!("unknown engine"),
    }
    Ok(())
}

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(engine) = env::var("RUIX_STORAGE_PROBE_CHILD") {
        return worker(
            &engine,
            Path::new(&engine),
            env::args().nth(1).as_deref() == Some("write"),
        )
        .await;
    }
    let dir = env::current_dir()?
        .join("target")
        .join(format!("probe-{}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    for engine in ["redb", "surrealkv"] {
        for (action, code) in [("write", 73), ("verify", 0)] {
            let status = Command::new(env::current_exe()?)
                .current_dir(&dir)
                .env("RUIX_STORAGE_PROBE_CHILD", engine)
                .arg(action)
                .status()?;
            assert_eq!(status.code(), Some(code));
        }
        println!("{engine} recovered all {N} records");
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
