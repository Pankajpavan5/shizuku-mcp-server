// Shizuku Relay app module. Kotlin is platform glue only; logic lives in Rust.
//
// Native libs are produced OUTSIDE Gradle with cargo-ndk (documented in
// android/README.md) into app/src/main/jniLibs/<abi>/libshizuku_relay.so.
// Library name loaded by NativeActivity / System.loadLibrary: "shizuku_relay".
plugins {
    id("com.android.application")
    kotlin("android")
}

// --- Env-provided keystore for release signing; debug keystore otherwise. ---
val keystoreFile: String? = System.getenv("KEYSTORE_FILE")
val keystorePassword: String? = System.getenv("KEYSTORE_PASSWORD")
val keyAlias: String? = System.getenv("KEY_ALIAS")
val keyPassword: String? = System.getenv("KEY_PASSWORD")
val hasReleaseKeystore: Boolean =
    !keystoreFile.isNullOrBlank() &&
        !keystorePassword.isNullOrBlank() &&
        !keyAlias.isNullOrBlank() &&
        !keyPassword.isNullOrBlank() &&
        file(keystoreFile!!).exists()

android {
    namespace = "com.shizukurelay"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.shizukurelay"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "1.0"

        // cargo-ndk builds these two ABIs (see android/README.md).
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }

        ndkVersion = "26.3.11579264"

        // No business logic in native glue; keep manifest lib name stable.
        manifestPlaceholders["libName"] = "shizuku_relay"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    signingConfigs {
        create("release") {
            if (hasReleaseKeystore) {
                storeFile = file(keystoreFile!!)
                storePassword = keystorePassword
                keyAlias = keyAlias
                keyPassword = keyPassword
            }
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("debug")
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            // Env keystore when present, debug keystore otherwise.
            signingConfig = if (hasReleaseKeystore) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
        resources {
            excludes += setOf("/META-INF/{AL2.0,LGPL2.1}")
        }
    }

    // No XML layouts. No resource shrinking requirements.
    androidResources {
        noCompress += listOf("so")
    }
}

dependencies {
    // Thin platform glue only.
    implementation("org.jetbrains.kotlin:kotlin-stdlib:1.9.24")

    // Shizuku API + provider. Pinned per requirements.
    implementation("dev.rikka.shizuku:api:13.1.5")
    implementation("dev.rikka.shizuku:provider:13.1.5")
}
