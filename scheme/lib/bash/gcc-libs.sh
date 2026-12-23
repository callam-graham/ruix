# The shared libraries of the glibc GCC (libstdc++, libgcc_s, libgomp,
# ...) on their own (Phase 28), so packages that load them do not keep the
# compiler. Environment: GNU_GCC_LIBS (the compiler's lib64).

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
    mkdir -p "${PREFIX}/lib"
    for file in "${GNU_GCC_LIBS}"/lib*.so.*; do
        case "${file}" in
            *.py) continue ;;
        esac
        cp -P "${file}" "${PREFIX}/lib/"
    done
    for file in "${PREFIX}"/lib/*; do
        [ -L "${file}" ] && continue
        chmod u+w "${file}"
        strip --strip-unneeded "${file}"
        shrink-runpath --replace "${GNU_GCC_LIBS}" "${PREFIX}/lib" "${file}"
    done
    test -e "${PREFIX}/lib/libstdc++.so.6"
    test -e "${PREFIX}/lib/libgcc_s.so.1"
    if grep -rlF "${GNU_GCC_LIBS}" "${PREFIX}"; then
        echo "ruix: these libraries still name the compiler" >&2
        exit 1
    fi
}
