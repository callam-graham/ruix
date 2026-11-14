(module
 (origin "unpacker" "917aa065380a1e0893485fdeef4bbf7dbe7dce08a9a6a5cef901607a68a5bf97")
 (origin "runner" "0e96f8f7c23ee012d6f175deb9ee40336d99e86b5dcf14419bf09bd733613041")
 (origin "cargo-source" "ea1de9f9e23107d97ee2b41a72c552f34064a593da503789218387aee59f3ba4")
 (origin "gnu-libs-source" "67b72fbe9ae073231fa3769bf6bb9c163e55ebf7efc108438e1421e3dd21ec44")
 (origin "gnu-loader" "c8438e4fde1934e61c88311633f00949ff645d5c04cdb8671fa3d78164d2f307")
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
