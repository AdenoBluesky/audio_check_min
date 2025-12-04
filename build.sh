#!/bin/sh

# ===== Buildroot のパス（必要に応じて調整）=====
export BR=/home/adeno/develop/licheepi-dev/buildroot-2025.02.6-2

# ===== sysroot パス =====
# Buildroot の toolchain の中にある sysroot
export STAGING=$BR/output/host/arm-buildroot-linux-gnueabihf/sysroot

# ===== pkg-config に sysroot を教える =====
export PKG_CONFIG_SYSROOT_DIR="$STAGING"
export PKG_CONFIG_PATH="$STAGING/usr/lib/pkgconfig:$STAGING/usr/share/pkgconfig"

# クロスを許可
export PKG_CONFIG_ALLOW_CROSS=1

if [ -x "$BR/output/host/bin/arm-linux-gnueabihf-pkg-config" ]; then
  export PKG_CONFIG="$BR/output/host/bin/arm-linux-gnueabihf-pkg-config"
elif [ -x "$BR/output/host/bin/arm-buildroot-linux-gnueabihf-pkg-config" ]; then
  export PKG_CONFIG="$BR/output/host/bin/arm-buildroot-linux-gnueabihf-pkg-config"
fi

# ===== Rust のクロスコンパイル設定 =====
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER="$BR/output/host/bin/arm-linux-gcc"
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_AR="$BR/output/host/bin/arm-linux-gcc-ar"


# デバッグ用に pkg-config の挙動を出してもいい
export PKG_CONFIG_DEBUG_SPEW=1

cargo build --release --target=armv7-unknown-linux-gnueabihf
