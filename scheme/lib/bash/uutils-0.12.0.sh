# uutils coreutils 0.12.0, the multicall `coreutils` with only `echo`, as in
# the Phase 3-6 full core profile, built by the source-built cargo 1.98.1
# for ruix (Phase 7 R5); static. Needs cargo-musl.sh. The crate archive is
# uutils-coreutils-0.12.0.tar.gz (not *.crate, which are its dependencies).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=coreutils-0.12.0
    gzip -dc "${DISTFILES}/uutils-coreutils-0.12.0.tar.gz" | tar --no-same-owner -xf -
    cargo_vendor
}

src_prepare() {
    cargo_env
}

src_configure() {
    :
}

src_compile() {
    cargo build --release --locked --offline --target "${cargo_triple}" \
        --no-default-features --features echo --bin coreutils
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp "target/${cargo_triple}/release/coreutils" "${PREFIX}/bin/coreutils"
    ln -s coreutils "${PREFIX}/bin/echo"
    test "$("${PREFIX}/bin/echo" hello from uutils)" = "hello from uutils"
}
