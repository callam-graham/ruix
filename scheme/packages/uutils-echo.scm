(module
 (origin "cargo" "ea1de9f9e23107d97ee2b41a72c552f34064a593da503789218387aee59f3ba4")
 (origin-tree "uutils-source" "a179dc3f3af0389cbd0a8d238ea047abbd72b47225bb49cbadb9a3824a44938e")
 (origin-tree "uutils-vendor" "d9221a204f5135748b0dcbd63ada4b76328c1283b826e675f73fd2724a97dac6")
 (origin "gnu-link" "aad533e8f7d2be9f8e1abaf4583849d0e46ae4898601defa72338d942471fd5")
 (origin "rustc-wrapper" "2ae80db02c9b554b8d5b4f85e4a4badc97a28bc7af72b2c7e9ce6da0a150b9e2")
 (origin "rustc" "e974f036b28565f37c0f3bd92ddefa809bee16c04f9dcf07b9ed96e05aaaf7c4")
 (origin "hoststd" "fa3ff450172a16c026944030230c5069947af93c728d9179971d44e5e0cfb561")
 (origin "targetstd" "bd9f35880de21dab0e387e84009c00001ae7836a4ba565cb16823f13f75f325f")
 (origin "gnu-libs" "67b72fbe9ae073231fa3769bf6bb9c163e55ebf7efc108438e1421e3dd21ec44")
 (package "uutils-echo" "x86_64-unknown-linux-gnu"
  (phase-derivation "cargo" "self"
   (list (seed-input "cargo" "cargo") (seed-input "source" "uutils-source")
         (seed-input "vendor" "uutils-vendor") (seed-input "gnu-link" "gnu-link")
         (seed-input "wrapper" "rustc-wrapper") (seed-input "compiler" "rustc")
         (seed-input "hoststd" "hoststd") (seed-input "targetstd" "targetstd")
         (seed-input "sysroot" "gnu-link") (seed-input "libs" "gnu-libs"))
   (list (ordinary-output "out"))
   (list
    (build-phase "compile"
     (list (input-path "cargo" "cargo-1.98.1-x86_64-unknown-linux-gnu/cargo/bin/cargo")
       "build" "--offline" "--locked" "--release" "--no-default-features"
       "--features" "echo" "--target" "x86_64-unknown-linux-musl"
       "--manifest-path" (input-path "source" "coreutils-0.12.0/Cargo.toml"))
     (list (environment "CARGO_BUILD_JOBS" "1")
           (environment "CARGO_HOME" "/tmp/cargo-home")
           (environment "CARGO_TARGET_DIR" "/tmp/cargo-target")
           (environment "HOME" "/tmp") (environment "PATH" "/nonexistent")
           (environment "RUSTC" "@input:compiler/rustc-1.98.1-x86_64-unknown-linux-gnu/rustc/bin/rustc")
           (environment "RUSTC_WRAPPER" "@input:wrapper")
           (environment "RUIX_RUST_SYSROOT" "@input:sysroot")
           (environment "RUIX_GNU_LINK_DIR" "@input:gnu-link")
           (environment "LD_LIBRARY_PATH" "@input:compiler/rustc-1.98.1-x86_64-unknown-linux-gnu/rustc/lib:/lib/x86_64-linux-gnu")
           (environment "CARGO_ENCODED_RUSTFLAGS" "--remap-path-prefix=@input:vendor=/vendor--remap-path-prefix=@input:source=/source--sysroot@input:sysroot-Clinker-flavor=ld.lld-Clinker=@input:sysroot/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld-Ctarget-feature=+crt-static"))
     (list "cargo" "source" "vendor" "gnu-link" "wrapper" "compiler" "hoststd" "targetstd" "sysroot" "libs")
     (list "out") (install-files "out" (list "cargo-target/x86_64-unknown-linux-musl/release/coreutils") (list "bin/echo"))
     (list) (working-directory "@build") (list
       (generated-file "cargo-home/config.toml"
         "[source.crates-io]\nreplace-with = \"vendored-sources\"\n[source.vendored-sources]\ndirectory = \"@input:vendor\"\n"))
     (list (derived-environment "RUSTC" "{}/bin/rustc" (list (input-reference "compiler" "rustc-1.98.1-x86_64-unknown-linux-gnu/rustc")))
           (derived-environment "RUSTC_WRAPPER" "{}" (list (input-reference "wrapper")))
           (derived-environment "RUIX_RUST_SYSROOT" "{}" (list (input-reference "sysroot")))
           (derived-environment "RUIX_GNU_LINK_DIR" "{}" (list (input-reference "gnu-link")))
           (derived-environment "LD_LIBRARY_PATH" "{}:/lib/x86_64-linux-gnu" (list (input-reference "compiler" "rustc-1.98.1-x86_64-unknown-linux-gnu/rustc/lib")))
           (derived-environment "CARGO_ENCODED_RUSTFLAGS" "--remap-path-prefix={}=/vendor--remap-path-prefix={}=/source--sysroot{}-Clinker-flavor=ld.lld-Clinker={}/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld-Ctarget-feature=+crt-static" (list (input-reference "vendor") (input-reference "source") (input-reference "sysroot") (input-reference "sysroot"))))
     (list (mkdir "cargo-home") (mkdir "cargo-target")))))
 (root "uutils-echo" "out"))
)
