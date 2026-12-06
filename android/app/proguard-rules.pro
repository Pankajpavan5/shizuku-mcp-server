# Shizuku Relay — ProGuard/R8 rules.
# App logic lives in Rust; keep the JNI surface and Shizuku glue intact.

# Keep native methods (JNI).
-keepclasseswithmembernames class * {
    native <methods>;
}

# Keep our thin Kotlin glue classes referenced by name from Rust JNI.
-keep class com.shizukurelay.** { *; }

# Keep JNI-exposed names.
-keepclassmembers class com.shizukurelay.** {
    @androidx.annotation.Keep <methods>;
    public static ** on*(...);
}

# NativeActivity host + foreground service referenced from the manifest.
-keep public class com.shizukurelay.MainActivity { *; }
-keep public class com.shizukurelay.RelayForegroundService { *; }

# Shizuku API (reflection + binder transact + provider).
-keep class rikka.shizuku.** { *; }
-keep class dev.rikka.shizuku.** { *; }
-keepclassmembers class rikka.shizuku.** { *; }
-dontwarn rikka.shizuku.**
-dontwarn dev.rikka.shizuku.**

# Shizuku provider.
-keep class rikka.shizuku.ShizukuProvider { *; }

# Kotlin.
-keep class kotlin.** { *; }
-dontwarn kotlin.**
-keepclassmembers class ** {
    @kotlin.Metadata <methods>;
}

# We do not obfuscate; names are used across the JNI boundary.
-dontobfuscate
