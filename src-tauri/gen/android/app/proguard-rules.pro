# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# Called from native code (JNI), which ProGuard cannot see. The libwebrtc of
# LiveKit renames its packages under `livekit.org` (webrtc, webrtc.audio,
# jni_zero), and all of libwebrtc.jar is called through JNI. Without this rule,
# R8 removed them from the release APK and the application crashed at startup
# (ClassNotFoundException livekit.org.jni_zero.JniZero); the debug APK, not
# minified, kept them.
-keep class livekit.org.** { *; }
# Referred to by JniZero.setJniClassLoader but missing from libwebrtc.jar; never
# loaded.
-dontwarn livekit.org.jni_zero.JniZeroJni
-keep class org.webrtc.** { *; }
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keep class com.sion.client.SionNatif { *; }
-keep class com.sion.client.CameraBridge { *; }
-keep class com.sion.client.CameraBridge$Companion { *; }
# Bridge of the predictive back gesture, called from JavaScript.
-keepclassmembers class com.sion.client.MobileNavigationBridge {
    @android.webkit.JavascriptInterface <methods>;
}
-keepclassmembers class com.sion.client.PartageBridge {
    @android.webkit.JavascriptInterface <methods>;
}
