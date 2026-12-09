# Python 3.13.18 for x86_64, static, built by the native GCC 13.4.0 for
# ruix (Phase 7 R3). Replaces the python-build-standalone runtime that
# Rust's bootstrap (x.py) used.
#
# Linked statically against the static-only musl (CC), with every
# standard-library extension module built in: after configure,
# Modules/Setup.stdlib's *shared* section is turned into *static*, so the
# interpreter needs no loader and no lib-dynload. zlib (ZLIB), liblzma (XZ)
# and libbz2 (BZIP2) are the R2.12 static libraries. No OpenSSL, libffi, sqlite, readline or Tk: modules that
# need them are skipped by configure. The release's pregenerated files
# (configure, the parser, frozen modules' sources) are used as shipped
# (R3 policy).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    CPPFLAGS="-I${ZLIB}/include -I${XZ}/include -I${BZIP2}/include" \
    LDFLAGS="-L${ZLIB}/lib -L${XZ}/lib -L${BZIP2}/lib -static" \
    /bin/sh ./configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --disable-shared \
        --disable-test-modules \
        --without-ensurepip
    sed -i 's/^\*shared\*$/*static*/' Modules/Setup.stdlib
    grep -q '^\*static\*$' Modules/Setup.stdlib
}

src_compile() {
    make "${MAKEJOBS}"
}

src_install() {
    make install
    "${PREFIX}/bin/python3" -c 'import bz2, hashlib, json, lzma, subprocess, tarfile, zlib; print("python ok")'
}
