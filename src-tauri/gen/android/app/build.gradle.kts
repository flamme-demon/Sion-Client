import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// The Kotlin component of `rustls-platform-verifier` must have EXACTLY the
// version of the `rustls-platform-verifier-android` crate in Cargo.lock.
val rustlsPlatformVerifierVersion: String = rootProject.file("../../Cargo.lock").readLines().let { lignes ->
    val i = lignes.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
    require(i >= 0) { "rustls-platform-verifier-android absent du Cargo.lock" }
    lignes[i + 1].substringAfter('"').substringBefore('"')
}

// The manifest of the TLS verifier imposes its network configuration even in
// debug. It is completed from its exact AAR: its revocation exceptions stay as
// they are, and the player can reach Rust on the loopback.
val verifierNetworkArchive = configurations.detachedConfiguration(
    dependencies.create("org.rustls:rustls-platform-verifier:$rustlsPlatformVerifierVersion@aar")
).apply { isTransitive = false }
val generateSionNetworkSecurityConfig = tasks.register<NetworkSecurityConfigTask>("generateSionNetworkSecurityConfig") {
    verifierArchive.from(verifierNetworkArchive)
    outputDirectory.set(layout.buildDirectory.dir("generated/sionNetworkSecurity/res"))
}

// Signing key of the published APKs (the one of the 1.x versions, or Android
// refuses the update): environment variables in CI (GitHub secrets, see
// release.yml), otherwise a local `keystore.properties`.
val cleSignature: Map<String, String>? = System.getenv("SION_KEYSTORE_FILE")?.let { fichier ->
    mapOf(
        "storeFile" to fichier,
        "storePassword" to System.getenv("SION_KEYSTORE_PASSWORD").orEmpty(),
        "keyAlias" to System.getenv("SION_KEY_ALIAS").orEmpty(),
        "keyPassword" to System.getenv("SION_KEY_PASSWORD").orEmpty(),
    )
} ?: rootProject.file("keystore.properties").takeIf { it.exists() }?.let { f ->
    val p = Properties().apply { f.inputStream().use { load(it) } }
    listOf("storeFile", "storePassword", "keyAlias", "keyPassword").associateWith { p.getProperty(it).orEmpty() }
}

android {
    compileSdk = 37
    // NDK of build-android.sh and of the CI (release.yml): without it, AGP
    // cannot strip the native library ("Unable to strip") and ships its 51 MB
    // of symbols.
    ndkVersion = "30.0.16248370"
    namespace = "com.sion.client"

    signingConfigs {
        create("release") {
            cleSignature?.let { cle ->
                storeFile = file(cle.getValue("storeFile"))
                storePassword = cle.getValue("storePassword")
                keyAlias = cle.getValue("keyAlias")
                keyPassword = cle.getValue("keyPassword")
            }
        }
    }

    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.sion.client"
        minSdk = 26
        targetSdk = 36
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".dev"
            // Can be installed next to the published version: the identifier
            // gets the `.dev` suffix (bundle.android.debugApplicationIdSuffix
            // in tauri.conf.json; Tauri erases an applicationIdSuffix written
            // here).
            versionNameSuffix = "-dev"
            // Otherwise the phone would show two "Sion" icons.
            resValue("string", "app_name", "Sion Dev")
            resValue("string", "main_activity_title", "Sion Dev")
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (System.getenv("SION_ESSAI_RELEASE") == "1") {
                // Local test of the release build (R8 included), installable
                // next to the published version and Sion Dev:
                // `SION_ESSAI_RELEASE=1 build-android.sh build`.
                applicationIdSuffix = ".essai"
                versionNameSuffix = "-essai"
                resValue("string", "app_name", "Sion Essai")
                resValue("string", "main_activity_title", "Sion Essai")
                signingConfig = signingConfigs.getByName("debug")
            } else if (cleSignature != null) {
                signingConfig = signingConfigs.getByName("release")
            }
            isMinifyEnabled = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    buildFeatures {
        buildConfig = true
        resValues = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_11) }
}

rust {
    rootDirRel = "../../../"
}

// Release only: the native library ships WITHOUT its symbols and COMPRESSED in
// the APK (156 MB, 51 of them function names; ~43 MB this way). The Tauri
// template keeps the symbols through `packaging` in the "debug" block, which
// actually applies to every variant: undone here for the release. A compressed
// library is unpacked at installation (a little more room on the phone, much
// less to download). The CI keeps the full version, to read a native crash
// (`android-symboles` artifact).
androidComponents {
    onVariants { variante ->
        variante.sources.res?.addGeneratedSourceDirectory(
            generateSionNetworkSecurityConfig, NetworkSecurityConfigTask::outputDirectory
        )
    }
    onVariants(selector().withBuildType("release")) { variante ->
        variante.packaging.jniLibs.keepDebugSymbols.set(emptySet())
        variante.packaging.jniLibs.useLegacyPackaging.set(true)
    }
}

dependencies {
    implementation("androidx.webkit:webkit:1.18.0")
    implementation("androidx.appcompat:appcompat:1.8.0")
    implementation("androidx.activity:activity-ktx:1.13.0")
    implementation("com.google.android.material:material:1.14.0")
    implementation("androidx.media:media:1.8.0")
    implementation("androidx.work:work-runtime-ktx:2.12.0")
    // Java classes of WebRTC (microphone, speaker), taken from the prebuilt
    // libwebrtc archive by build-scripts/build-android.sh.
    implementation(files("libs/libwebrtc.jar"))
    implementation("org.rustls:rustls-platform-verifier:$rustlsPlatformVerifierVersion")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

// AGP's K2 lint crashes on applied Kotlin scripts outside its source roots.
// Tauri generates only dependency calls and a Kotlin configuration alias;
// applying the same calls as Groovy keeps plugin discovery and lint enabled.
// https://android.googlesource.com/platform/tools/base/+/44330ad8b855e38930c70ca44f65e781dd95d1ab
val tauriScript = file("tauri.build.gradle.kts").readText()
val kotlinAlias = "val implementation = configurations.getByName(\"implementation\")"
require(tauriScript.contains(kotlinAlias)) { "Tauri's generated dependency script format changed" }
val tauriGroovyScript = layout.buildDirectory.file("generated/tauri/tauri.build.gradle").get().asFile
tauriGroovyScript.parentFile.mkdirs()
val groovyDependencies = tauriScript.replace(kotlinAlias, "")
if (!tauriGroovyScript.exists() || tauriGroovyScript.readText() != groovyDependencies) {
    tauriGroovyScript.writeText(groovyDependencies)
}
apply(from = tauriGroovyScript)
