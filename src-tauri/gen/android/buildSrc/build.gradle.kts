plugins {
    `kotlin-dsl`
}

// Build output goes to the Rust build folder of tools/build-android.mjs, never into the project:
// that can be in Dropbox, which syncs it (over a gigabyte) and locks files during a build.
val mzBuild: String = System.getenv("MZ_ANDROID_TARGET_DIR")
    ?: System.getenv("LOCALAPPDATA")?.let { "$it/MultiZilla-android-build" }
    ?: "${System.getProperty("user.home")}/.cache/multizilla-android-build"
layout.buildDirectory.set(File(mzBuild, "gradle/buildSrc"))

gradlePlugin {
    plugins {
        create("pluginsForCoolKids") {
            id = "rust"
            implementationClass = "RustPlugin"
        }
    }
}

repositories {
    google()
    mavenCentral()
}

dependencies {
    compileOnly(gradleApi())
    implementation("com.android.tools.build:gradle:9.5.2")
}

