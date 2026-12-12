# Ninja 1.13.2, static, built by R2.12's GCC 13.4.0 against the system
# musl with Ninja's own bootstrap script (configure.py --bootstrap), for
# meson-package (Phase 21). Its unit tests need GoogleTest, which ruix
# does not have; Meson's builds exercise it.

src_unpack() {
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    :
}

src_compile() {
    CXX="g++ --sysroot=${MUSL}" CXXFLAGS="-O2" LDFLAGS="-static" \
        python3 configure.py --bootstrap --verbose
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp ninja "${PREFIX}/bin/"
    "${PREFIX}/bin/ninja" --version
}
