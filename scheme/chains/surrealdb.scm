;; SurrealDB on the source-built Rust (scheme/lib/surrealdb.scm).
;;   ruix build scheme/chains/surrealdb.scm --store DIR
(import "../lib/surrealdb.scm")
(module surrealdb
        (root "surrealdb-4.0.2" "out"))
