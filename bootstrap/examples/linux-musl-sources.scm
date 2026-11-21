(module
 (origin "unpacker" "ae71ba8748d3baa87468fc22a1d38006a917c97bf8033cda714d9585944ddd9c")
 (origin "linux-source" "4059d394cbf8e9548df36d37e0b8a80c4409ac4e14ecc5019a72a770ef7b41ba")
 (origin "musl-source" "a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4")
 (unpack-source "linux-tree" "x86_64-unknown-linux-gnu" "unpacker" "linux-source" "tar.xz")
 (unpack-source "musl-tree" "x86_64-unknown-linux-gnu" "unpacker" "musl-source" "tar.gz")
 (root "linux-tree" "out")
 (root "musl-tree" "out"))
