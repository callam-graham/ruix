
# Appended to rustc-xpy.sh for rustc 1.98.1-wasm (Phase 23): the same
# compiler, linked against llvm-wasm-1.98.1 (LLVM with the WebAssembly
# target), with the standard library for wasm32-wasip2 as well, built
# against wasi-libc (WASI_LIBC), and wasm-component-ld, the linker rustc
# uses for that target (it runs lld's wasm-ld, found on PATH, and turns
# the result into a component). Components are built with
# `cargo build --target wasm32-wasip2`.

eval "$(declare -f src_configure | sed '1s/src_configure/xpy_configure/')"
src_configure() {
    xpy_configure
    sed -i "s|^target = \[\"${triple}\"\]$|target = [\"${triple}\", \"wasm32-wasip2\"]|" bootstrap.toml
    sed -i 's|^extended = false$|extended = true|; s|^tools = \["cargo"\]$|tools = ["cargo", "wasm-component-ld"]|' bootstrap.toml
    cat >> bootstrap.toml <<TOML

[target.wasm32-wasip2]
wasi-root = "${WASI_LIBC}"
cc = "${LLVM}/bin/clang"
ar = "${LLVM}/bin/llvm-ar"
TOML
    grep -q '"wasm32-wasip2"\]$' bootstrap.toml
    grep -q '^extended = true$' bootstrap.toml
    grep -q 'wasm-component-ld' bootstrap.toml
}

src_compile() {
    python3 x.py build --stage 1 library
    python3 x.py build --stage 1 src/tools/cargo src/tools/wasm-component-ld
}

eval "$(declare -f src_install | sed '1s/src_install/xpy_install/')"
src_install() {
    xpy_install
    tools="${PREFIX}/lib/rustlib/${triple}/bin"
    if [ ! -x "${tools}/wasm-component-ld" ]; then
        mkdir -p "${tools}"
        cp "$(find "build/${triple}" -path '*/release/wasm-component-ld' -type f | head -n 1)" "${tools}/"
    fi
    test -d "${PREFIX}/lib/rustlib/wasm32-wasip2/lib"
    test -x "${tools}/wasm-component-ld"
}
