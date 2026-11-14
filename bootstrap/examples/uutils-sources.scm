(module
 (origin "unpacker" "497d96e080a569a3ab57c262697d7242ac1ef21ce6bfc25ec79e69ad5f7d7bb6")
 (origin "uutils-source" "a179dc3f3af0389cbd0a8d238ea047abbd72b47225bb49cbadb9a3824a44938e")
 (origin "uutils-vendor" "d9221a204f5135748b0dcbd63ada4b76328c1283b826e675f73fd2724a97dac6")
 (unpack-source "uutils-tree" "x86_64-unknown-linux-gnu" "unpacker" "uutils-source" "tar.gz")
 (unpack-source "uutils-vendor-tree" "x86_64-unknown-linux-gnu" "unpacker" "uutils-vendor" "tar.xz")
 (root "uutils-tree" "out")
 (root "uutils-vendor-tree" "out"))
