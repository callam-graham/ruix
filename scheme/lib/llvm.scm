;; LLVM for the desktop (Phase 27 step 5), against glibc: Mesa's llvmpipe
;; (its software renderer compiles shaders to machine code with LLVM) and
;; iris (Intel: Mesa's OpenCL C compiler, mesa_clc, precompiles its
;; shaders with Clang, the SPIR-V translator and SPIRV-Tools), and
;; libclang for bindgen (niri's PipeWire bindings). Chain entry:
;; scheme/chains/desktop-llvm.scm (CI stage `desktop-llvm`).
;;
;; - LLVM 23.1.8 with Clang, as shared libraries (libLLVM.so,
;;   libclang-cpp.so, libclang.so) with the X86 and AMDGPU targets (radeonsi
;;   with LLVM), built by the glibc GCC. Not the WebAssembly toolchain's
;;   LLVM 22 (wasm-toolchain.scm), which is static musl.
;; - SPIRV-Headers (the commit SPIRV-Tools 2026.5 pins in its DEPS file,
;;   three commits past the one the translator names), SPIRV-Tools 2026.5
;;   and the SPIRV-LLVM-Translator 23.1.4 (LLVMSPIRVLib), as Mesa requires
;;   for its OpenCL C compiler.
;;
;; Archives as served (2026-12-20): LLVM's GitHub release; GitHub's
;; archives of the SPIR-V projects' tags and of SPIRV-Headers' commit.
(import "build-system.scm")
(import "pkgconf.scm")

(define llvm-package llvm-package-name)
(define spirv-headers-package "spirv-headers-fb1379425b16")
(define spirv-tools-package "spirv-tools-2026.5")
(define spirv-llvm-translator-package "spirv-llvm-translator-23.1.4")

(define llvm
  (declarations
   pkgconf
   (security-identity llvm-package "cpe:2.3:a:llvm:llvm:23.1.8")
   (cmake-package llvm-package "llvm-project-23.1.8.src.tar.xz"
                  "3c29e3e3f31b01df916fabbbf3590bb1901e6e88f96daa1891f9722a33916433"
                  (list "https://github.com/llvm/llvm-project/releases/download/llvmorg-23.1.8/llvm-project-23.1.8.src.tar.xz")
                  (source-directory "llvm-project-23.1.8.src")
                  ;; pkgconf for its linker flags: -rpath-link to GCC's
                  ;; libraries, as C programs linking libLLVM (clang's fuzzer
                  ;; dictionary) need libstdc++ found for it.
                  (build-inputs "python-3.13.18" pkgconf-package-name)
                  ;; The build is LLVM's own directory of the monorepo.
                  (prepare-commands "cd llvm")
                  (configure-flags "-DLLVM_ENABLE_PROJECTS=clang"
                                   "-DLLVM_TARGETS_TO_BUILD=X86;AMDGPU"
                                   "-DLLVM_HOST_TRIPLE=x86_64-unknown-linux-gnu"
                                   "-DLLVM_DEFAULT_TARGET_TRIPLE=x86_64-unknown-linux-gnu"
                                   "-DLLVM_BUILD_LLVM_DYLIB=ON" "-DLLVM_LINK_LLVM_DYLIB=ON"
                                   "-DCLANG_LINK_CLANG_DYLIB=ON" "-DLLVM_ENABLE_RTTI=ON"
                                   "-DLLVM_INSTALL_UTILS=ON"
                                   "-DLLVM_INCLUDE_TESTS=OFF" "-DLLVM_INCLUDE_BENCHMARKS=OFF"
                                   "-DLLVM_INCLUDE_EXAMPLES=OFF" "-DLLVM_INCLUDE_DOCS=OFF"
                                   "-DCLANG_INCLUDE_TESTS=OFF" "-DCLANG_INCLUDE_DOCS=OFF"
                                   "-DCLANG_ENABLE_STATIC_ANALYZER=OFF"
                                   "-DLLVM_ENABLE_BINDINGS=OFF" "-DLLVM_ENABLE_ZLIB=OFF"
                                   "-DLLVM_ENABLE_ZSTD=OFF" "-DLLVM_ENABLE_LIBXML2=OFF"
                                   "-DLLVM_ENABLE_LIBEDIT=OFF" "-DLLVM_ENABLE_FFI=OFF")
                  ;; Checks of what Mesa and bindgen use: the shared
                  ;; library, both targets, and Clang compiling OpenCL C to
                  ;; SPIR-V-ready bitcode and C for AMD's GPUs.
                  (post-install-commands
                   (string-append
                    "\"${PREFIX}/bin/llvm-config\" --shared-mode | grep -qx shared\n"
                    "\"${PREFIX}/bin/llvm-config\" --targets-built | grep -qw AMDGPU\n"
                    "test -e \"${PREFIX}/lib/libclang-cpp.so\" && test -e \"${PREFIX}/lib/libclang.so\"\n"
                    "printf '__kernel void k(__global int *p) { p[0] = 1; }\\n' > ruix-t.cl\n"
                    "\"${PREFIX}/bin/clang\" -cc1 -triple spir64-unknown-unknown -emit-llvm-bc -cl-std=CL2.0 ruix-t.cl -o ruix-t.bc\n"
                    "printf 'int f(int x) { return x * 2; }\\n' > ruix-t.c\n"
                    "\"${PREFIX}/bin/clang\" --target=amdgcn-amd-amdhsa -mcpu=gfx1030 -ffreestanding -O2 -c ruix-t.c -o ruix-t.o\n"
                    "test -s ruix-t.bc && test -s ruix-t.o\n"
                    ;; Developers' Python scripts, which would keep Python.
                    "rm -r \"${PREFIX}/bin/hmaptool\" \"${PREFIX}/bin/git-clang-format\" \"${PREFIX}/share/clang/clang-format-diff.py\" \"${PREFIX}/share/opt-viewer\""))
                  (without-tests "LLVM's and Clang's lit suites (some 100,000 tests) take hours longer than the build; the install checks compile with it instead"))
   ;; Header files and grammars only.
   (cmake-package spirv-headers-package "SPIRV-Headers-fb1379425b16e58dcbdda7be0f8604a7f5cdce78.tar.gz"
                  "392a1bdee677e72186fa1bebca50231bc66a3c266ea3288a8aec5f2ff61e0074"
                  (list "https://github.com/KhronosGroup/SPIRV-Headers/archive/fb1379425b16e58dcbdda7be0f8604a7f5cdce78.tar.gz")
                  (source-directory "SPIRV-Headers-fb1379425b16e58dcbdda7be0f8604a7f5cdce78"))
   (cmake-package spirv-tools-package "SPIRV-Tools-2026.5.tar.gz"
                  "ae39751afefb074ada047871beae5dce488d5f0c1c8144e778e0518db5fc8fca"
                  (list "https://github.com/KhronosGroup/SPIRV-Tools/archive/refs/tags/v2026.5.tar.gz")
                  (source-directory "SPIRV-Tools-2026.5")
                  (build-inputs spirv-headers-package "python-3.13.18")
                  (configure-flags (string-append "-DSPIRV-Headers_SOURCE_DIR=@input:" spirv-headers-package)
                                   "-DBUILD_SHARED_LIBS=ON" "-DSPIRV_TOOLS_BUILD_STATIC=OFF"
                                   "-DSPIRV_WERROR=OFF" "-DSPIRV_SKIP_TESTS=ON")
                  (post-install-commands
                   (string-append
                    "printf 'OpCapability Shader\\nOpMemoryModel Logical GLSL450\\n' > ruix-t.spvasm\n"
                    "\"${PREFIX}/bin/spirv-as\" ruix-t.spvasm -o ruix-t.spv && \"${PREFIX}/bin/spirv-dis\" ruix-t.spv | grep -q Shader\n"
                    "rm \"${PREFIX}/bin/spirv-lesspipe.sh\""))
                  (without-tests "its suite needs GoogleTest, Effcee and RE2's sources in external/"))
   (cmake-package spirv-llvm-translator-package "SPIRV-LLVM-Translator-23.1.4.tar.gz"
                  "8fdf6e9f1991b883af31e7592bb535f7191a1f24438ad8b833099a0989725e86"
                  (list "https://github.com/KhronosGroup/SPIRV-LLVM-Translator/archive/refs/tags/v23.1.4.tar.gz")
                  (source-directory "SPIRV-LLVM-Translator-23.1.4")
                  (build-inputs llvm-package spirv-headers-package spirv-tools-package
                                "python-3.13.18" pkgconf-package-name)
                  (configure-flags (string-append "-DLLVM_DIR=@input:" llvm-package "/lib/cmake/llvm")
                                   (string-append "-DLLVM_EXTERNAL_SPIRV_HEADERS_SOURCE_DIR=@input:"
                                                  spirv-headers-package)
                                   "-DBUILD_SHARED_LIBS=ON" "-DLLVM_SPIRV_INCLUDE_TESTS=OFF")
                  ;; OpenCL C through Clang and the translator to SPIR-V.
                  (post-install-commands
                   (string-append
                    "printf '__kernel void k(__global int *p) { p[0] = 1; }\\n' > ruix-t.cl\n"
                    "clang -cc1 -triple spir64-unknown-unknown -emit-llvm-bc -cl-std=CL2.0 ruix-t.cl -o ruix-t.bc\n"
                    "\"${PREFIX}/bin/llvm-spirv\" ruix-t.bc -o ruix-t.spv && test -s ruix-t.spv"))
                  (without-tests "its lit suite needs LLVM's lit and test utilities from LLVM's build tree"))))
