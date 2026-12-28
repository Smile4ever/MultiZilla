import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

// Build output goes to the Rust build folder of tools/build-android.mjs, never into the project:
// that can be in Dropbox, which syncs it (over a gigabyte) and locks files during a build.
val mzBuild: String = System.getenv("MZ_ANDROID_TARGET_DIR")
    ?: System.getenv("LOCALAPPDATA")?.let { "$it/MultiZilla-android-build" }
    ?: "${System.getProperty("user.home")}/.cache/multizilla-android-build"
layout.buildDirectory.set(File(mzBuild, "gradle/app"))

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// MultiZilla's release key (CI, tools/build-android.mjs); without it Android's debug key
val releaseKeystore: String? = System.getenv("MZ_ANDROID_KEYSTORE")?.takeIf { it.isNotEmpty() }

android {
    compileSdk = 37
    namespace = "org.itsafeature.MultiZilla"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "org.itsafeature.MultiZilla"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("MZ_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("MZ_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("MZ_ANDROID_KEY_PASSWORD")
            }
        }
    }
    // The plugin programs (lib<program>.so, see tools/build-android.mjs) must be real files in
    // the app's native library folder, the only place Android lets an app run programs from:
    // extracted at install time, not read from inside the APK.
    packaging {
        jniLibs.useLegacyPackaging = true
    }
    sourceSets.getByName("main").jniLibs.srcDir(File(mzBuild, "plugin-libs"))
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
            signingConfig = if (releaseKeystore != null) signingConfigs.getByName("release") else signingConfigs.getByName("debug")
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
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
