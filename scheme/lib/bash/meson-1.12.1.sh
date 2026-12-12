# Meson 1.12.1 for meson-package (Phase 21): the source tree under
# lib/meson and bin/meson, which runs it with R3's Python (PYTHON).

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
    :
}

src_install() {
    mkdir -p "${PREFIX}/lib/meson" "${PREFIX}/bin"
    cp -R meson.py mesonbuild "${PREFIX}/lib/meson/"
    cat > "${PREFIX}/bin/meson" <<WRAPPER
#!/bin/sh
exec ${PYTHON}/bin/python3 ${PREFIX}/lib/meson/meson.py "\$@"
WRAPPER
    chmod 755 "${PREFIX}/bin/meson"
    "${PREFIX}/bin/meson" --version
}
