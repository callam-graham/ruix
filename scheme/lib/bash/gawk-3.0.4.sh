# gawk 3.0.4, for ruix (Phase 7 R2.6).
#
# Adapted from live-bootstrap steps/gawk-3.0.4/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later
#
# ruix change: keeps the release's pregenerated awktab.c (bison output)
# instead of regenerating it, since this chain has no bison yet
# (live-bootstrap builds bison first). Recorded as a pregenerated-file
# exception for R3 in docs/phase7-bootstrap.md.

src_prepare() {
    default
    rm pc/config.h
}

src_install() {
    default

    # Install data files
    install -d "${DESTDIR}${PREFIX}/share/awk/"
    for file in awklib/eg/lib/*.awk; do
        install -m 644 "$file" "${DESTDIR}${PREFIX}/share/awk/"
    done
}
