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

// Release builds are signed with this computer's own key (made by
// scripts/android/build.sh, its password beside it), so each installs over
// the last.
val keyDir = System.getProperty("user.home") + "/.local/share/ichioshi-android"
val ichioshiKey = file("$keyDir/ichioshi.keystore")
val signingPassword = file("$keyDir/keystore.properties").takeIf { it.exists() }?.let { f ->
    Properties().apply { f.inputStream().use { load(it) } }.getProperty("password")
}

android {
    compileSdk = 37
    signingConfigs {
        create("ichioshi") {
            if (ichioshiKey.exists() && signingPassword != null) {
                storeFile = ichioshiKey
                storePassword = signingPassword
                keyAlias = "ichioshi"
                keyPassword = signingPassword
            }
        }
    }
    namespace = "app.ichioshi"
    defaultConfig {
        // Servers at home are often plain HTTP.
        manifestPlaceholders["usesCleartextTraffic"] = "true"
        applicationId = "app.ichioshi"
        // Android 11: the library goes in the Download folder (scoped
        // storage, no permission needed).
        minSdk = 30
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (ichioshiKey.exists() && signingPassword != null) {
                signingConfig = signingConfigs.getByName("ichioshi")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // The themes' letters (their licences with them), for the player.
    sourceSets["main"].assets.srcDir("../../../../../assets/fonts/themes")
    buildFeatures {
        buildConfig = true
    }
    packaging {
        // libmpv brings its own C++ runtime too.
        jniLibs.pickFirsts.add("**/libc++_shared.so")
        // The native libraries compressed in the APK (half its size; the
        // phone unpacks them when installing).
        jniLibs.useLegacyPackaging = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    // The player: mpv's engine, for Android.
    implementation("dev.jdtech.mpv:libmpv:1.1.0")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    // Reading another device's pairing QR code: Google's code scanner (its
    // own screen, from Play services; the app needs no camera permission).
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // The game runtime (GameNative's and Winlator's, GPL-3.0): its parts
    // unpacked (tar, xz, zstd), its settings, its logging.
    implementation("org.apache.commons:commons-compress:1.27.1")
    implementation("org.tukaani:xz:1.10")
    implementation("com.github.luben:zstd-jni:1.5.6-9@aar")
    implementation("androidx.datastore:datastore-preferences:1.1.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("com.jakewharton.timber:timber:5.0.1")
    implementation("androidx.collection:collection:1.5.0")
    implementation("androidx.core:core-ktx:1.16.0")
    // Steam on the phone (signing in, your licences, downloading a game's
    // depots): JavaSteam (MIT).
    implementation("in.dragonbra:javasteam:1.8.0")
    implementation("in.dragonbra:javasteam-depotdownloader:1.8.0")
    // (Its crypto: JavaSteam loads Bouncy Castle's provider by name, and
    // doesn't bring it.)
    implementation("org.bouncycastle:bcprov-jdk18on:1.87")
    // Protobuf, JavaSteam's own (only at run time there): its services'
    // messages (your Steam playtime) built here.
    implementation("com.google.protobuf:protobuf-java:4.31.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
