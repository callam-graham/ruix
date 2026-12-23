#!/usr/bin/env bash
# Phase 28, the trial of a shell for /bin/sh: runs the constructs ruix's
# scripts and service scripts rely on in the candidate, named `sh`, and in
# dash, and compares output and exit status. brush takes over from dash when
# this passes and the services, network and router gates pass with it.
#
#   bootstrap/test-posix-shell.sh <candidate> <dash>
set -uo pipefail
[[ $# == 2 ]] || { sed -n '2,8s/^# \{0,1\}//p' "$0" >&2; exit 2; }
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir "$work/candidate" "$work/dash" "$work/cwd"
ln -s "$(realpath "$1")" "$work/candidate/sh"; ln -s "$(realpath "$2")" "$work/dash/sh"
cd "$work/cwd"
passed=0; failed=0
check() { # check <name> <script>: standard output and status must agree
  local out=()
  for shell in candidate dash; do
    out+=("$(PATH="$work/$shell:$PATH" timeout 10 "$work/$shell/sh" -c "$2" sh one "two words" 2>/dev/null </dev/null; echo "status $?")")
  done
  if [[ ${out[0]} == "${out[1]}" ]]; then passed=$((passed + 1)); return; fi
  failed=$((failed + 1))
  echo "differs: $1"; sed 's/^/  candidate: /' <<<"${out[0]}"; sed 's/^/  dash:      /' <<<"${out[1]}"
}
check "arguments" 'echo $# "$2"; shift; for a; do echo "$a"; done; set -- a "b c"; echo "$@"'
check "expansion" 'x=foo.tar.gz; echo ${x##*.} ${x%.gz} ${#x} ${nope:-none} ${x:+set} $((3 * (1 + 2)))'
check "field splitting" 'IFS=:; for i in a:b:c; do echo $i; done; v=x:y; for i in $v; do echo $i; done'
check "set -e" 'set -e; false; echo no'
check "set -e in conditions" 'set -eu; f() { return 3; }; f || echo $?; if false; then :; fi; ! true || echo t; echo end'
check "set -u" 'sh -c "set -u; echo \$nope; echo no" || echo failed'
check "case and globs" 'for w in abc a.b -x ""; do case $w in a*c) echo 1;; *.*) echo 2;; -?) echo 3;; *) echo 4;; esac; done'
check "here-documents" 'cat <<E
$((2 * 3)) $(echo y) "q"
E
cat <<"E"
$x `y`
E'
check "read loops" 'printf "%s\n" "a  b" "c\\d" | while IFS= read -r l; do echo "<$l>"; done'
check "redirections" 'exec 3>out; echo a >&3; echo b >>out; { echo c; echo d >&2; } 2>>out; exec 3>&-; cat out'
check "command substitution" 'x=$(echo a; exit 3); echo "$x $?"; y=$(cat /nope) || echo failed'
check "command not found" 'nope-nope; echo $?'
check "exec" 'exec echo replaced; echo no'
check "umask" 'umask 077; : > f; ls -l f | cut -c1-10; umask'
check "script on standard input" 'printf "echo in; exit 6" | sh; echo $?'
check "background and wait" '(exit 7) & wait $!; echo $?'
check "EXIT trap" 'trap "echo bye" EXIT; exit 3'
check "EXIT trap in a subshell" '(trap "echo sub" EXIT; echo in); echo out'
check "kill sends SIGTERM" 'sleep 5 & kill $!; wait $!; echo $?'
check "kill -TERM" 'sleep 5 & kill -TERM $!; wait $!; echo $?'
check "kill -0" 'kill -0 $$ && echo alive'
check "TERM trap" 'trap "echo caught; exit 5" TERM; kill -TERM $$; echo no'
check "TERM trap during wait" 'trap "echo caught; exit 5" TERM; (sleep 1; kill -TERM $$) & wait; echo no'
check "TERM trap after a command" 'trap "echo caught; exit 5" TERM; (sleep 0.5; kill -TERM $$) & sleep 1; echo no'
check "ignored signals" 'trap "" TERM; sh -c "kill -TERM \$\$; echo ignored"'
echo "$passed as in dash, $failed different"
[[ $failed == 0 ]]
