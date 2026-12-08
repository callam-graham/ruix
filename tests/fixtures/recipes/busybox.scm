(module
 (origin "unpacker" "5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3")
 (origin "busybox-source" "3311dff32e746499f4df0d5df04d7eb396382d7e108bb9250e7b519b837043a4")
 (origin "buildroot-sdk" "d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406")
 (origin "busybox" "b7b1e25a39e5795e35ab1ae023762173fc084b5fc3eaa62741d93c6f056f138d")
 (origin "host-make" "8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96115515559d1466fa7")
 (origin "busybox-config" "57c2b2c003f8457d977fb145f0d5867383e0bda11180670ff59ee0a9ab13c14a")
 (origin "bzip2" "73c91e1c22b53ac6923ed29bb7b8b0fcde315bb7c69634e51e6ec6efd3f53351")
 (unpack-source "busybox-source-tree" "x86_64-unknown-linux-gnu" "unpacker" "busybox-source" "tar.gz")
 (package "busybox" "x86_64-unknown-linux-gnu"
  (phase-derivation "make" "self"
   (list (package-input "source" "busybox-source-tree" "out")
         (seed-input "sdk" "buildroot-sdk") (seed-input "bzip2" "bzip2")
         (seed-input "make" "host-make") (seed-input "busybox" "busybox")
         (seed-input "config" "busybox-config"))
   (list (ordinary-output "out"))
   (list
    (build-phase "configure"
     (list (input-path "make" "self") "-C" "/tmp/source" "O=/tmp/build"
           "ARCH=x86_64" "CROSS_COMPILE=@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-"
           "HOSTCC=@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-gcc"
           "-j1" "oldconfig")
     (list (environment "PATH" "/tmp/tools:@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin")
           (environment "CC" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-gcc")
           (environment "AR" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-ar")
           (environment "RANLIB" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-ranlib")
           (environment "LD_LIBRARY_PATH" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/lib:/lib/x86_64-linux-gnu")
           (environment "HOME" "/tmp"))
     (list "source" "sdk" "bzip2" "make" "busybox" "config") (list "out")
     (list) (configure-options (configure-flag "oldconfig"))
     (working-directory "@build/build") (list) (list)
     (list (mkdir "tools") (mkdir "build")
           (applet-symlinks "busybox" "tools")
           (symlink "@input:bzip2/bin/bzip2" "tmp/tools/bzip2")
           (copy-tree "source" "busybox-1.37.0" "source" "writable")
           (declared-file-copy "config" "busybox.config" "build/.config" "0644")
           (replace-one "source" "tmp/source/Makefile" "/bin/pwd" "pwd")))
    (build-phase "compile"
     (list (input-path "make" "self") "-C" "/tmp/source" "O=/tmp/build"
           "ARCH=x86_64" "CROSS_COMPILE=@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-"
           "HOSTCC=@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-gcc"
           "-j1" "busybox")
     (list (environment "PATH" "/tmp/tools:@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin")
           (environment "CC" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-gcc")
           (environment "AR" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-ar")
           (environment "RANLIB" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-ranlib")
           (environment "LD_LIBRARY_PATH" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/lib:/lib/x86_64-linux-gnu")
           (environment "HOME" "/tmp"))
     (list "source" "sdk" "bzip2" "make" "busybox" "config") (list "out"))
    (build-phase "install" (list "copy" "/tmp/build/busybox" "@output:out/bin/busybox")
     (list) (list "source" "sdk" "bzip2" "make" "busybox" "config") (list "out")
     (install-files "out" (list "busybox") (list "bin/busybox"))))))
 (root "busybox" "out"))
