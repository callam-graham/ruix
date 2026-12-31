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
