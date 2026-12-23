# gzip, gunzip and zcat of the build tools' gzip, for installed systems
# (Phase 28): its other scripts name the bootstrap's grep, which every
# system would otherwise hold.

src_unpack() {
    mkdir "${dirname}"
}

src_prepare() {
    :
}

src_configure() {
    :
}

src_compile() {
    :
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    for command in gzip gunzip zcat; do
        cp "$(command -v "${command}")" "${PREFIX}/bin/${command}"
    done
    echo "ruix" | "${PREFIX}/bin/gzip" -c | PATH="${PREFIX}/bin:${PATH}" "${PREFIX}/bin/zcat" | grep -qx ruix
    if grep -rl /ruix/store "${PREFIX}"; then
        echo "ruix: these commands name other packages" >&2
        exit 1
    fi
}
