# ruix itself (the `ruix` command and the `steelman` PID 1), built from a
# pinned commit by the source-built rustc and cargo 1.98.1, for ruix
# (Phase 7 R5). Statically linked against the system musl, so they run on
# any x86_64 Linux host, outside the store too. Needs cargo-musl.sh.
#
#   COMMIT  the ruix commit; its GitHub archive is ruix-${COMMIT}.tar.gz

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="ruix-${COMMIT}"
    gzip -dc "${DISTFILES}/ruix-${COMMIT}.tar.gz" | tar --no-same-owner -xf -
    cargo_vendor
    patch_chunks
}

src_prepare() {
    cargo_env
}

src_configure() {
    :
}

src_compile() {
    cargo build --release --locked --offline --target "${cargo_triple}" --bin ruix --bin steelman
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp "target/${cargo_triple}/release/ruix" "target/${cargo_triple}/release/steelman" "${PREFIX}/bin/"
    # The built ruix evaluates and checks its own recipes.
    "${PREFIX}/bin/ruix" check-recipes
}
