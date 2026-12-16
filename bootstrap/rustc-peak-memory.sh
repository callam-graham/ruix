#!/bin/sh
# A RUSTC_WRAPPER that runs rustc under GNU time and appends its peak
# resident memory (KB; the largest of rustc and the linker it runs), crate
# name, kind and seconds to $RSS_LOG. Used by measure-surrealdb.yml.
name=; prev=
for arg in "$@"; do
    [ "$prev" = --crate-name ] && name=$arg
    prev=$arg
done
case " $* " in
    *" --test "*) kind=test ;;
    *"--crate-type bin"*) kind=bin ;;
    *) kind=lib ;;
esac
[ -n "$name" ] || exec "$@"
exec /usr/bin/time -a -o "$RSS_LOG" -f "%M $name $kind %e" "$@"
