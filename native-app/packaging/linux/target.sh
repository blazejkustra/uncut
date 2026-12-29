# What the compilers need to build for $TARGETARCH, also when this computer is of another kind.
case "$TARGETARCH" in
  amd64) PROCESSOR=x86_64 ;;
  arm64) PROCESSOR=aarch64 ;;
  *) echo "Uncut's server is made for amd64 and arm64, not for $TARGETARCH" >&2; exit 1 ;;
esac
TRIPLET="$PROCESSOR-linux-gnu"
RUST_TARGET="$PROCESSOR-unknown-linux-gnu"
export "CC_${PROCESSOR}_unknown_linux_gnu=$TRIPLET-gcc"
export "CXX_${PROCESSOR}_unknown_linux_gnu=$TRIPLET-g++"
export "CARGO_TARGET_$(echo "$PROCESSOR" | tr a-z A-Z)_UNKNOWN_LINUX_GNU_LINKER=$TRIPLET-gcc"
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_LIBDIR="/usr/lib/$TRIPLET/pkgconfig:/usr/share/pkgconfig"
export CARGO_TARGET_DIR=/target CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_STRIP=symbols
