#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ANDROID_HOME:?Set ANDROID_HOME}"
: "${ANDROID_NDK_ROOT:?Set ANDROID_NDK_ROOT}"
: "${JAVA_HOME:?Set JAVA_HOME}"
: "${APK_KEYSTORE:?Set APK_KEYSTORE to a test or release keystore outside this tree}"
: "${APK_KEY_ALIAS:?Set APK_KEY_ALIAS}"
: "${APK_STORE_PASSWORD:?Set APK_STORE_PASSWORD via environment}"
export JAVA_HOME PATH="$JAVA_HOME/bin:$PATH"
bt="$ANDROID_HOME/build-tools/35.0.0"
p="$ANDROID_HOME/platforms/android-35/android.jar"
tc="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$tc/aarch64-linux-android29-clang"
export CC_aarch64_linux_android="$tc/aarch64-linux-android29-clang"
export CXX_aarch64_linux_android="$tc/aarch64-linux-android29-clang++"
export AR_aarch64_linux_android="$tc/llvm-ar"
export LIBCLANG_PATH="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/lib"
mkdir -p dist/staging/lib/arm64-v8a
cargo build --locked -p al-suraa-mobile --target aarch64-linux-android --release --message-format=json-render-diagnostics > dist/cargo-build.json
python3 - <<'PYDEX'
import json, shutil
from pathlib import Path
matches = []
for line in Path("dist/cargo-build.json").read_text().splitlines():
    row = json.loads(line)
    if row.get("reason") == "build-script-executed" and "/vendor/slint-android" in row.get("package_id", ""):
        matches.append(Path(row["out_dir"]) / "classes.dex")
assert len(matches) == 1 and matches[0].is_file(), matches
shutil.copyfile(matches[0], "dist/staging/classes.dex")
PYDEX
cp target/aarch64-linux-android/release/libal_suraa.so dist/staging/lib/arm64-v8a/
"$bt/aapt2" compile --dir android/res -o dist/resources.zip
"$bt/aapt2" link -I "$p" --manifest android/AndroidManifest.xml -o dist/base.apk dist/resources.zip
# NativeActivity loads the library from the APK; it is extracted by PackageManager.
python3 - <<'PY'
from zipfile import ZipFile, ZIP_DEFLATED
with ZipFile("dist/base.apk", "a", compression=ZIP_DEFLATED) as out:
    out.write("dist/staging/lib/arm64-v8a/libal_suraa.so", "lib/arm64-v8a/libal_suraa.so")
    out.write("dist/staging/classes.dex", "classes.dex")
PY
"$bt/zipalign" -f 4 dist/base.apk dist/aligned.apk
"$bt/apksigner" sign --ks "$APK_KEYSTORE" --ks-key-alias "$APK_KEY_ALIAS" --ks-pass env:APK_STORE_PASSWORD --out dist/Al-Suraa-Rust-arm64.apk dist/aligned.apk
"$bt/apksigner" verify --verbose dist/Al-Suraa-Rust-arm64.apk
