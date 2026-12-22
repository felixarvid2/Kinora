fn main() {
    // libmpv and libavcodec for Android: scripts/android-dependencies.sh.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let abi = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64-v8a",
            Ok("arm") => "armeabi-v7a",
            Ok("x86_64") => "x86_64",
            other => panic!("no libmpv for this processor: {other:?}"),
        };
        let root = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it");
        println!("cargo:rustc-link-search=native={root}/gen/android/app/src/main/jniLibs/{abi}");
        println!("cargo:rustc-link-lib=dylib=avcodec");
    }
    tauri_build::build()
}
