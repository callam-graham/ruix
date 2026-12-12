# The Meson build system (meson-package): meson setup, meson compile,
# meson test, meson install, with Ninja. Needs build-common.sh.
# Environment:
#   CONFIGURE_FLAGS  further meson setup arguments (-Dname=value, word-split)

src_configure() {
    # No subproject downloads: dependencies are build inputs.
    meson setup ruix-build \
        --prefix="${PREFIX}" \
        --libdir=lib \
        --buildtype=release \
        --wrap-mode=nodownload \
        -Dc_args="${CPPFLAGS}" \
        -Dcpp_args="${CPPFLAGS}" \
        ${CONFIGURE_FLAGS}
}

src_compile() {
    meson compile -C ruix-build -j "${RUIX_BUILD_CORES:-1}"
    if ruix_run_tests; then
        meson test -C ruix-build --print-errorlogs --num-processes "${RUIX_BUILD_CORES:-1}"
    fi
}

src_install() {
    meson install -C ruix-build --no-rebuild
    ruix_finish_install
}
