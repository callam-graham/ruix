(module
 (origin "unpacker" "5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3")
 (origin "runner" "2312da3b61868aca111d8d8cbd29cf497edec0cd1a5440825173d6d18a53c42e")
 (origin "cargo-source" "ea1de9f9e23107d97ee2b41a72c552f34064a593da503789218387aee59f3ba4")
 (origin "gnu-libs-source" "2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c")
 (origin "gnu-loader" "438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0")
 (unpack-source "cargo-tree" "x86_64-unknown-linux-gnu" "unpacker" "cargo-source" "tar.xz")
 (unpack-source "gnu-libs" "x86_64-unknown-linux-gnu" "unpacker" "gnu-libs-source" "tar")
 (package "cargo-version" "x86_64-unknown-linux-gnu"
  (derivation-with-mounts "runner" "self"
   (list "cargo-1.98.1-x86_64-unknown-linux-gnu/cargo/bin/cargo" "--version")
   (list (environment "LD_LIBRARY_PATH" "/lib/x86_64-linux-gnu") (environment "HOME" "/tmp"))
   (list (seed-input "runner" "runner") (seed-input "loader" "gnu-loader")
         (package-input "tool" "cargo-tree" "out") (package-input "libs" "gnu-libs" "out"))
   (list (ordinary-output "out"))
   (list (runtime-mount "/lib64/ld-linux-x86-64.so.2" "loader" "self") (runtime-mount "/lib/x86_64-linux-gnu" "libs" "self"))))
 (root "cargo-version" "out"))
