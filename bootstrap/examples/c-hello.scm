(module
 (origin "unpacker" "917aa065380a1e0893485fdeef4bbf7dbe7dce08a9a6a5cef901607a68a5bf97")
 (origin "runner" "0e96f8f7c23ee012d6f175deb9ee40336d99e86b5dcf14419bf09bd733613041")
 (origin "buildroot-sdk" "75c2c1cc0b455546375f44c545885e6d8cbe5396219376da5f2ddf4d2312dd15")
 (origin "gnu-libs-source" "67b72fbe9ae073231fa3769bf6bb9c163e55ebf7efc108438e1421e3dd21ec44")
 (origin "gnu-loader" "c8438e4fde1934e61c88311633f00949ff645d5c04cdb8671fa3d78164d2f307")
 (origin "hello-c-source" "2393ddb52d0a06a31cbc550ce870c4bd18780917878bcfad2ff609ca61b95cd7")
 (unpack-source "buildroot-sdk-tree" "x86_64-unknown-linux-gnu" "unpacker" "buildroot-sdk" "tar.gz")
 (unpack-source "gnu-libs" "x86_64-unknown-linux-gnu" "unpacker" "gnu-libs-source" "tar")
 (package "c-hello" "x86_64-unknown-linux-gnu"
  (derivation-with-mounts "runner" "self"
   (list "--artifact" "--tool-lib" "x86_64-buildroot-linux-musl_sdk-buildroot/lib"
         "x86_64-buildroot-linux-musl_sdk-buildroot/bin/x86_64-buildroot-linux-musl-gcc"
         "-B" "@input:tool/x86_64-buildroot-linux-musl_sdk-buildroot/bin" "-static" "-x" "c" "@input:source" "-o" "@output:out")
   (list (environment "LD_LIBRARY_PATH" "/lib/x86_64-linux-gnu") (environment "HOME" "/tmp") (environment "PATH" "/nonexistent"))
   (list (seed-input "runner" "runner") (seed-input "loader" "gnu-loader") (seed-input "source" "hello-c-source")
         (package-input "tool" "buildroot-sdk-tree" "out") (package-input "libs" "gnu-libs" "out"))
   (list (ordinary-output "out"))
   (list (runtime-mount "/lib64/ld-linux-x86-64.so.2" "loader" "self") (runtime-mount "/lib/x86_64-linux-gnu" "libs" "self"))))
 (root "c-hello" "out"))
