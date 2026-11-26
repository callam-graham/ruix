(module
 (origin "unpacker" "5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3")
 (origin "linux-source" "4059d394cbf8e9548df36d37e0b8a80c4409ac4e14ecc5019a72a770ef7b41ba")
 (origin "musl-source" "a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4")
 (unpack-source "linux-tree" "x86_64-unknown-linux-gnu" "unpacker" "linux-source" "tar.xz")
 (unpack-source "musl-tree" "x86_64-unknown-linux-gnu" "unpacker" "musl-source" "tar.gz")
 (root "linux-tree" "out")
 (root "musl-tree" "out"))
