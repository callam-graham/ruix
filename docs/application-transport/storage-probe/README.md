# Embedded storage comparison

The [ruix recipe](../../../scheme/lib/surrealdb.scm) builds the SurrealDB
4.0.2 executable with SurrealKV support. An [embedded Rust application](https://surrealdb.com/docs/reference/rust/embedding)
runs its own engine without a database daemon. It needs its own private
directory, SDK build and dependency review. The packaged executable cannot
be linked as the SDK. The probe pins the matching engine version 1.2.0.
Its independently resolved lock is not the distribution's patched server lock.

| Candidate | Linux packages | Median commit | 95th percentile | Recovered |
| --- | ---: | ---: | ---: | ---: |
| redb 5.0.1 | 2 | 50.7 ms | 92.7 ms | 256/256 |
| Direct SurrealKV 1.2.0 | 88 | 12.1 ms | 79.8 ms | 256/256 |
| Embedded SurrealDB 4.0.2, only kv-surrealkv | 438 | unmeasured | unmeasured | untested |

31 December 2026, Linux x86-64 development host, debug builds, one
sequential run, redb first. Counts include the candidate and unique normal
and build package versions for this host, excluding the harness. Package
count is not a security score or a measure of linked size. The full SDK
was resolved only. Its build and measurements belong on a larger runner.

Each engine writes 256 distinct 72-byte keys and eight-byte values in
individual immediate transactions. The timer includes a lookup and commit.
The writer exits without running destructors. A new process checks every
value. This exercises process recovery with the operating system still
alive. It does not establish power-loss durability or compare full gateway
throughput. The witness also needs a policy comparison and a quota update.
Use [immediate redb commits](https://docs.rs/redb/5.0.1/redb/enum.Durability.html)
and explicitly request immediate durability on direct SurrealKV transactions.

From this directory on Linux with Rust installed, run on a disposable
filesystem with space for the build. The probe creates a private directory
under the local target directory. Keep the working directory on the disk
being measured.

```sh
for db in redb surrealkv surrealdb; do
    cargo tree --locked --features "$db" -e normal,build --prefix none --no-dedupe |
        sort -u | awk -v db="$db" 'END { print db, NR-1 }'
done
cargo run --locked --features tokio,redb,surrealkv
```

Repeat with release builds and randomized order before comparing machines.
SurrealKV now runs the isolated witness suite. Keep redb as a comparison
and consider a separate full SDK adapter if application queries justify it. See the [roadmap](../roadmap.md).

## Two-host baseline, 1 January 2027

One sequential pass per host with the same stripped x86-64 musl debug
binary, redb first, on disposable directories. Each writer exited without
running destructors. A fresh process recovered all 256 keys and values
for each of the four runs.

| Host and filesystem | Engine | Median commit | 95th percentile | Maximum |
| --- | --- | ---: | ---: | ---: |
| Physical gateway, ext4 | redb | 3.30 ms | 5.24 ms | 9.66 ms |
| Physical gateway, ext4 | SurrealKV | 4.03 ms | 5.05 ms | 5.28 ms |
| Development container, ZFS | redb | 55.75 ms | 122.55 ms | 236.91 ms |
| Development container, ZFS | SurrealKV | 12.55 ms | 88.13 ms | 174.42 ms |

Use the development host figures when planning the next witness trial.
Measure the full transaction and queue under load before setting deadlines.
The gateway's disk reported write-back caching. Both kernels remained
running throughout. These measurements cannot establish power-loss safety.
