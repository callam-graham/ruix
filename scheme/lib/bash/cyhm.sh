# can-you-hear-me's `cyhm` (dictation daemon, CLI and HTTP API), built from
# a pinned commit by the source-built rustc and cargo 1.98.1, statically
# linked against the system musl. Needs the ruix channel's cargo-musl.sh.
#
#   COMMIT  the can-you-hear-me commit; its archive is
#           can-you-hear-me-${COMMIT}.tar.gz (GitHub's archive of the commit)

src_unpack() {
    dirname="can-you-hear-me-${COMMIT}"
    gzip -dc "${DISTFILES}/can-you-hear-me-${COMMIT}.tar.gz" | tar --no-same-owner -xf -
    cargo_vendor
}

src_prepare() {
    cargo_env
}

src_configure() {
    :
}

src_compile() {
    cargo build --release --locked --offline --target "${cargo_triple}" -p cyhm --bin cyhm
}

src_install() {
    mkdir -p "${PREFIX}/bin" "${PREFIX}/share/doc/cyhm"
    cp "target/${cargo_triple}/release/cyhm" "${PREFIX}/bin/"
    cp README.md config.example.toml "${PREFIX}/share/doc/cyhm/"
    "${PREFIX}/bin/cyhm" --help > /dev/null
}
