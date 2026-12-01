# binutils 2.30 built by tcc against musl, for ruix (Phase 7 R2.7).
#
# Adapted from live-bootstrap steps/binutils-2.30/pass1.sh (commit
# a49273cb), SPDX-License-Identifier: GPL-3.0-or-later.
#
# ruix change: live-bootstrap regenerates every autotools, bison, flex,
# texinfo and opcode-table output with tools this chain does not have yet
# (autoconf/automake, perl, bison, flex). This step uses the release
# tarball's pregenerated files instead (a recorded R3 exception), so it
# skips live-bootstrap's patches, which only touch those generators'
# inputs. Configuration and build commands are upstream's.

src_prepare() {
    :
}

src_configure() {
    for dir in intl libiberty opcodes bfd binutils gas gprof ld zlib; do
        cd $dir

        # BUILDFIXED=1 is specifically for zlib, to avoid needing to
        # regenerate inffixed.h. Instead, it generates the information from
        # it at runtime.
        # Similarly, DYNAMIC_CRC_TABLE=1 for crc32.h.
        LD="true" AR="tcc -ar" CC="tcc" \
            CFLAGS="-DBUILDFIXED=1 -DDYNAMIC_CRC_TABLE=1" \
            ./configure \
            --disable-nls \
            --enable-deterministic-archives \
            --enable-64-bit-bfd \
            --build="${TARGET/-musl/-gnu}" \
            --host="${TARGET/-musl/-gnu}" \
            --target="${TARGET/-musl/-gnu}" \
            --program-prefix="" \
            --prefix="${PREFIX}" \
            --libdir="${LIBDIR}" \
            --with-sysroot= \
            --srcdir=. \
            --enable-compressed-debug-sections=all \
            lt_cv_sys_max_cmd_len=32768
        cd ..
    done
}

src_compile() {
    make -C bfd headers
    for dir in libiberty zlib bfd opcodes binutils gas gprof ld; do
        make "${MAKEJOBS}" -C $dir tooldir=${PREFIX} CPPFLAGS="-DPLUGIN_LITTLE_ENDIAN" MAKEINFO=true
    done
}

src_install() {
    for dir in libiberty zlib bfd opcodes binutils gas gprof ld; do
        make -C $dir tooldir=${PREFIX} DESTDIR="${DESTDIR}" install MAKEINFO=true
    done

    # Create triplet symlinks
    cd "${DESTDIR}${PREFIX}/bin"
    for f in *; do
        ln -s "${PREFIX}/bin/${f}" "${TARGET}-${f}"
    done
}
