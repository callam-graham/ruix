(module
 (origin "unpacker" "ae71ba8748d3baa87468fc22a1d38006a917c97bf8033cda714d9585944ddd9c")
 (origin "runner" "2312da3b61868aca111d8d8cbd29cf497edec0cd1a5440825173d6d18a53c42e")
 (origin "buildroot-sdk" "d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406")
 (origin "gnu-libs-source" "2280a78917c4f6e09ec4ce8e3b1bc9c368b3881376ba6baa515b0d2057e6a46c")
 (origin "gnu-loader" "438c546d8e8cc48496bf3a95f753051afd9db66a629a74e31a9ded71586b56e0")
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
