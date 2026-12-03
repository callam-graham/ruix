# mrustc 0.12.0 and minicargo, built by the native GCC 13.4.0 for ruix
# (Phase 7 R4). mrustc is a Rust compiler written in C++ that emits C; it
# bootstraps rustc 1.90.0 (scheme/lib/bash/rustc-1.90.0-mrustc.sh).
#
# The programs are linked statically against the system musl (MUSL) with
# zlib (ZLIB). The Makefile embeds `git` and `date` output in the version
# string: there is no git here (those fields come out empty), and a date
# shim prints the epoch. The output is the whole source tree with bin/
# filled in (share/mrustc), because the rustc build runs mrustc's own
# makefiles, patches and build-script overrides. One upstream fix made
# after the release is applied (src_prepare).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    # Upstream aea331a4 (2026-02-17, after v0.12.0), "HIR Typecheck - Fix an
    # out-of-bounds write": without it mrustc corrupts its heap and
    # segfaults type-checking crossbeam-epoch while building rustc 1.90.0
    # (mrustc issue #388, also on musl).
    patch -p1 <<'EOF'
--- a/src/hir_typeck/expr_cs.cpp
+++ b/src/hir_typeck/expr_cs.cpp
@@ -8014,7 +8014,10 @@ void Typecheck_Code_CS(const typeck::ModuleState& ms, t_args& args, const ::HIR:
                             const auto& t = context.m_ivars.get_type(tr);
                             if(const auto* te = t.data().opt_Infer()) {
                                 DEBUG("Disable IVar " << te->index);
-                                context.possible_ivar_vals[te->index].force_disable = true;
+                                // NOTE: if this ivar hasn't had possibilties applied, then it might not have a slot in the list yet.
+                                if( te->index < context.possible_ivar_vals.size() ) {
+                                    context.possible_ivar_vals.at(te->index).force_disable = true;
+                                }
                             }
                             return false;
                         };
EOF
    mkdir -p "${base_dir}/../shim"
    printf '#!/bin/sh\necho "Thu,  1 Jan 1970 00:00:00 +0000"\n' > "${base_dir}/../shim/date"
    chmod 755 "${base_dir}/../shim/date"
    PATH="${base_dir}/../shim:${PATH}"
    export PATH
}

src_configure() {
    :
}

mrustc_make() {
    make CXX="g++ --sysroot=${MUSL} -static" CC="gcc --sysroot=${MUSL} -static" \
        CXXFLAGS_EXTRA="-I${ZLIB}/include" LIBS="-L${ZLIB}/lib -lz" "$@"
}

src_compile() {
    mrustc_make "${MAKEJOBS}"
    mrustc_make "${MAKEJOBS}" -C tools/minicargo
}

src_install() {
    test -x bin/mrustc
    test -x bin/minicargo
    mkdir -p "${PREFIX}/share" "${PREFIX}/bin"
    rm -rf .obj tools/*/.obj
    cp -R . "${PREFIX}/share/mrustc"
    ln -s ../share/mrustc/bin/mrustc "${PREFIX}/bin/mrustc"
    ln -s ../share/mrustc/bin/minicargo "${PREFIX}/bin/minicargo"
}
