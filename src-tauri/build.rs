fn main() {
    // Android voice: the JNI functions of libwebrtc (`Java_livekit_org_webrtc_*`,
    // called by libwebrtc.jar) must stay in libapp_lib.so. webrtc-sys asks for them
    // in its own build script, but the `rustc-link-arg` of a dependency does not
    // apply to our final library: the linker removed them, and voice crashed when
    // WebRTC was created (UnsatisfiedLinkError on SoftwareVideoEncoderFactory).
    let android = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android");
    if android {
        webrtc_sys_build::configure_jni_symbols().expect("symboles JNI de libwebrtc");
    }
    // Android: segments of libapp_lib.so aligned on 16 KB. Phones with 16 KB
    // pages (Android 15+) refuse to load the library otherwise, and Android
    // already warns about it on debug builds.
    if android {
        println!("cargo:rustc-link-arg=-Wl,-z,max-page-size=16384");
    }
    tauri_build::build()
}
