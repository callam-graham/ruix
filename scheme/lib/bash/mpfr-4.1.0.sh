# MPFR 4.1.0 built by GCC 4.0.4, for ruix (Phase 7 R2.9).
#
# Adapted from live-bootstrap steps/mpfr-4.1.0/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later.
# ruix changes: no autoreconf (the release's configure is used); the step's
# patch and mparam.h are applied directly, since coreutils 5.0's cp has no
# --no-preserve for the default prepare stage. The pregenerated
# RedInvLog2Table in strtofr.c is regenerated, as upstream does.

src_prepare() {
    patch -d.. -Np0 < "${patch_dir}/strtofr-gen-fix.patch"

    # Remove pregenerated table in strtofr.c
    sed -i '/^  {/,/ };$/d' src/strtofr.c
    cp src/strtofr.c src/strtofr.c.old
    sed -i '/int RedInvLog2Table/ s/$/};/' src/strtofr.c
}

src_configure() {
    ./configure \
        --prefix="${PREFIX}" \
        --libdir="${LIBDIR}" \
        --build="${TARGET}" \
        --host="${TARGET}" \
        --with-gmp="${GMP}" \
        --disable-shared

    # Disable tuning as that might cause non-reproducible build
    cp "${files_dir}/mparam.h" src/mparam.h
}

src_compile() {
    make "${MAKEJOBS}" MAKEINFO=true

    cd src
    cat > strtofr_gen.c <<EOT
#include <stdio.h>
#include <gmp.h>
#include <mpfr.h>
EOT
    # Enable the bit of code that generates the table
    sed -n '/^#define N 8$/,/^}$/p' strtofr.c >> strtofr_gen.c
    gcc strtofr_gen.c -o strtofr_gen -std=gnu99 -I. -I"${GMP}/include" -L.libs -L"${GMP}/lib" -lmpfr -lgmp
    ./strtofr_gen 2>strtofr_table >/dev/null
    echo "};" >> strtofr_table
    sed "/int RedInvLog2Table/ r strtofr_table" strtofr.c.old > strtofr.c
    cd ..

    make "${MAKEJOBS}" MAKEINFO=true
}

src_install() {
    make MAKEINFO=true install
}
