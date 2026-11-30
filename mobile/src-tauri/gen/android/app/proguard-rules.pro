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

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile
# The player: found by name (Tauri loads the plugin; libmpv calls back into
# its class from native code).
-keep class app.ichioshi.** { *; }
-keep class dev.jdtech.mpv.** { *; }

# The game runtime (GameNative's and Winlator's): its native libraries call
# back into its classes by name.
-keep class com.winlator.** { *; }
-keep class com.github.luben.zstd.** { *; }
-dontwarn com.github.luben.zstd.**
-dontwarn org.brotli.dec.**
-dontwarn org.objectweb.asm.**
-dontwarn com.github.luben.zstd.util.**

# Steam on the phone (JavaSteam): its messages are protobuf's (found by
# reflection), its callbacks by class.
-keep class in.dragonbra.javasteam.** { *; }
-keep class com.google.protobuf.** { *; }
-dontwarn in.dragonbra.javasteam.**
-dontwarn org.slf4j.**
-dontwarn io.ktor.**
-dontwarn okhttp3.internal.**
-dontwarn org.bouncycastle.**
# (Bouncy Castle's provider is loaded by name, its algorithms by reflection.)
-keep class org.bouncycastle.** { *; }
-dontwarn java.lang.management.**
