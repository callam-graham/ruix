(module
 (origin "unpacker" "917aa065380a1e0893485fdeef4bbf7dbe7dce08a9a6a5cef901607a68a5bf97")
 (origin "musl-source" "a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4")
 (origin "buildroot-sdk" "75c2c1cc0b455546375f44c545885e6d8cbe5396219376da5f2ddf4d2312dd15")
 (origin "host-make" "8a229baf64671988cfb5af43ba3070c6ce7214cf32bcf96155115559d1466fa7")
 (origin "busybox" "7edb0ba7f576110fde3d61b3850718f9506dfb3d5951737167b96854f273b39a")
 (unpack-source "musl-source-tree" "x86_64-unknown-linux-gnu" "unpacker" "musl-source" "tar.gz")
 (package "musl" "x86_64-unknown-linux-gnu"
  (phase-derivation "make" "self"
   (list (package-input "source" "musl-source-tree" "out")
         (seed-input "sdk" "buildroot-sdk")
         (seed-input "make" "host-make") (seed-input "busybox" "busybox"))
   (list (ordinary-output "out"))
   (list
    (build-phase "configure"
     (list (input-path "source" "musl-1.2.5" "configure"))
     (list (environment "PATH" "/tmp/tools:@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/bin")
           (environment "CC" (input-path "sdk" "x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-gcc"))
           (environment "AR" (input-path "sdk" "x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-ar"))
           (environment "RANLIB" (input-path "sdk" "x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-ranlib"))
           (environment "LD_LIBRARY_PATH" "@input:sdk/x86_64-buildroot-linux-musl_sdk-buildroot/lib:/lib/x86_64-linux-gnu")
           (environment "HOME" "/tmp"))
     (list "source" "sdk" "make" "busybox") (list "out")
     (list)
     (configure-options
      (configure-value "--prefix" "/usr")
      (configure-value "--syslibdir" "/lib")
      (configure-value "--target" "x86_64-buildroot-linux-musl")))
    (build-phase "compile" (list (input-path "make" "self")) (list)
     (list "make" "sdk") (list "out"))
    (build-phase "install" (list (input-path "make" "self") "install" "DESTDIR=@output:out") (list)
     (list "make" "sdk") (list "out")
     (install-files "out" (list "usr" "lib") (list "usr" "lib"))))))
 (root "musl" "out"))
