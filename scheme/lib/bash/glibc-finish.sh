# Appended to build-common.sh in builds against glibc (Phase 28): after
# installation, remove libtool's .la files (they name every library and
# header directory of the build, and nothing here links with them), and
# load GCC's libraries from gcc-libs instead of the compiler.
#   GNU_GCC_LIBS  the glibc GCC's lib64
#   GCC_LIBS      gcc-libs' lib

eval "$(declare -f ruix_finish_install | sed '1s/^ruix_finish_install/ruix_finish_install_common/')"
ruix_finish_install() {
    ruix_finish_install_common
    find "${PREFIX}" -name '*.la' -type f -delete
    find "${PREFIX}" -type f -exec shrink-runpath --replace "${GNU_GCC_LIBS}" "${GCC_LIBS}" {} +
}
