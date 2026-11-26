(module
 (origin "unpacker" "5b13129c48fdf5d687334818ed4d28f6a9ba1fa56454c78e4da781a0b2568cb3")
 (origin "uutils-source" "a179dc3f3af0389cbd0a8d238ea047abbd72b47225bb49cbadb9a3824a44938e")
 (origin "uutils-vendor" "d9221a204f5135748b0dcbd63ada4b76328c1283b826e675f73fd2724a97dac6")
 (unpack-source "uutils-tree" "x86_64-unknown-linux-gnu" "unpacker" "uutils-source" "tar.gz")
 (unpack-source "uutils-vendor-tree" "x86_64-unknown-linux-gnu" "unpacker" "uutils-vendor" "tar.xz")
 (root "uutils-tree" "out")
 (root "uutils-vendor-tree" "out"))
