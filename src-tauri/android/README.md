# The Android app

The project Gradle builds is `src-tauri/gen/android`: made by `tauri android
init`, then changed by hand, so do not run `init` again over it. Kinora's own
Kotlin is in `app/src/main/java/app/kinora`; its other half is
`src-tauri/src/android.rs`.

## Build

The same package runs on phones, tablets and televisions (`KINORA_TV` in
`Bridge.kt`, `isTv` in `src/lib/device.ts`).

Needs Java 21, Rust with the targets `aarch64-linux-android`,
`armv7-linux-androideabi` and `x86_64-linux-android`, Node 22, `nasm`, `patch` and the Android SDK with
`platforms;android-36`, `build-tools;36.1.0` and `ndk;28.2.13676358`.

```sh
export ANDROID_HOME=~/Android/Sdk NDK_HOME=~/Android/Sdk/ndk/28.2.13676358
export TARGET_RANLIB=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib   # for OpenSSL
# For the 32-bit package, which makes its own bindings to libmpv:
export LIBCLANG_PATH=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/lib CLANG_PATH=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/clang
export BINDGEN_EXTRA_CLANG_ARGS_armv7_linux_androideabi=--sysroot=$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot
scripts/android-dependencies.sh          # libmpv, ffmpeg and ffprobe, once
npm ci
npx tauri android build --apk --target aarch64      # phones and tablets
npx tauri android build --apk --target armv7        # television boxes with a 32-bit Android
npx tauri android build --apk --target x86_64 --debug   # the emulator
```

## Sign

Android installs signed packages only, and takes an update only when it is
signed with the same key as the version it replaces. CI builds unsigned
packages and tests them with a key it throws away; the key of the releases is
kept outside this repository, by its owner.

```sh
scripts/android-sign.sh <unsigned.apk> <signed.apk> <release.jks>   # asks for the password
```

Losing that key means that everyone has to uninstall Kinora, and lose its
library, to get the next version.

## Test

`node scripts/android-app-test.mjs <signed.apk> <folder>` installs the app on
the device `adb` sees and uses it. **It removes an installed Kinora first**, so
do not run it with your own phone attached.
