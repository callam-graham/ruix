# GLib's code generators written in Python (Phase 28), kept out of GLib so
# that programs loading its libraries do not keep Python. GLib's recipe
# leaves them in share/glib-2.0/tools. Environment: GLIB, PYTHON.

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
    mkdir -p "${PREFIX}/bin" "${PREFIX}/share/glib-2.0"
    for tool in glib-mkenums glib-genmarshal gdbus-codegen; do
        sed "1s|.*|#!${PYTHON}/bin/python3|" "${GLIB}/share/glib-2.0/tools/${tool}" > "${PREFIX}/bin/${tool}"
        chmod 755 "${PREFIX}/bin/${tool}"
    done
    # gdbus-codegen finds its modules relative to itself.
    ln -s "${GLIB}/share/glib-2.0/codegen" "${PREFIX}/share/glib-2.0/codegen"
    for tool in glib-mkenums glib-genmarshal gdbus-codegen; do
        "${PREFIX}/bin/${tool}" --help > /dev/null
    done
}
