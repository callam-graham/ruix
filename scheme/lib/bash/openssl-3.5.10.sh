# libcrypto from OpenSSL 3.5.10, static, with headers, for Linux's
# certificate tools (extract-cert), built by the native GCC 13.4.0 for ruix
# (Phase 7 R2.12). Replaces the Alpine libcrypto the Phase 3 kernel build
# imported. Configure is Perl (perl-5.42.3 from the R2.12 tools).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL}" perl ./Configure linux-x86_64 \
        --prefix="${PREFIX}" \
        --libdir=lib \
        --openssldir=/etc/ssl \
        no-shared no-module no-tests no-docs no-apps
}

src_compile() {
    make "${MAKEJOBS}" build_libs
}

src_install() {
    make install_dev
}
