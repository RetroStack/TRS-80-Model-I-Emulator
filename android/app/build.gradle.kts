import org.gradle.internal.os.OperatingSystem

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "org.retrostack.trs80"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.retrostack.trs80"
        // 26 is where `AudioTrack.Builder` and the `O`-era text APIs the keyboard uses
        // arrive without a compatibility path. Below it the emulator itself is fine —
        // the Rust builds back to 21 — but the sound would need a second implementation
        // for a vanishing share of devices.
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        ndk {
            // The four the Play Store serves. `armeabi-v7a` is still a third of the
            // installed base in some markets and the emulator runs perfectly well on it;
            // the two x86 ABIs are for the Android emulator and for Chromebooks.
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64", "x86")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
        debug {
            // A debug build of an emulator is still an emulator: leaving the suffix off
            // would mean a debug install replacing a release one, which on a phone is
            // how someone loses the disks in their sandbox.
            applicationIdSuffix = ".debug"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
    }
    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
        jniLibs {
            // The Rust library is already stripped and compressed badly; leaving it
            // uncompressed lets the loader map it instead of copying it out, which on a
            // cold start is the difference between a visible pause and none.
            useLegacyPackaging = false
        }
    }
    // Where the Rust build puts its output. Not `src/main/jniLibs`, which is a source
    // directory people edit — this is generated, and a clean must be free to delete it.
    sourceSets["main"].jniLibs.srcDir(layout.buildDirectory.dir("rustJniLibs"))
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.documentfile)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material3.window)

    testImplementation(libs.junit)

    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.espresso.core)
    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    debugImplementation(libs.androidx.compose.ui.tooling)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
}

// ---------------------------------------------------------------------------------
// The Rust library
// ---------------------------------------------------------------------------------
//
// Built by `cargo ndk`, which is a small wrapper that points Cargo at the NDK's
// toolchain for each ABI and lays the results out the way `jniLibs` expects. Doing it
// by hand means a linker argument per ABI in `.cargo/config.toml` that has to be kept
// in step with the NDK's directory layout, and that layout has changed twice.
//
// Deliberately a real task with declared inputs and outputs rather than an `exec` in
// the configuration phase, so an incremental build does not shell out to Cargo on every
// sync, and so Gradle's cache works on it.

val rustDir = layout.projectDirectory.dir("../rust")
val jniLibsDir = layout.buildDirectory.dir("rustJniLibs")

val abiTargets = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "armeabi-v7a" to "armv7-linux-androideabi",
    "x86_64" to "x86_64-linux-android",
    "x86" to "i686-linux-android",
)

fun cargoNdkExecutable(): String =
    if (OperatingSystem.current().isWindows) "cargo-ndk.exe" else "cargo-ndk"

val buildRust by tasks.registering {
    group = "build"
    description = "Builds the emulator's Rust library for every Android ABI"

    // Everything the output depends on: this crate and the emulator crates it uses.
    inputs.dir(rustDir)
    inputs.dir(layout.projectDirectory.dir("../../crates"))
    outputs.dir(jniLibsDir)

    doLast {
        val release = gradle.startParameter.taskNames.any { it.contains("Release", true) }
        val profile = if (release) "release" else "debug"
        val out = jniLibsDir.get().asFile
        out.mkdirs()

        val args = mutableListOf("ndk")
        abiTargets.keys.forEach { args += listOf("-t", it) }
        args += listOf("-o", out.absolutePath, "--platform", "26", "build")
        if (release) args += "--release"

        val result = providers.exec {
            workingDir = rustDir.asFile
            commandLine = listOf("cargo") + args
            isIgnoreExitValue = true
        }
        val code = result.result.get().exitValue
        if (code != 0) {
            // The two things that are actually wrong, said plainly. A raw Cargo failure
            // here is usually "cargo-ndk is not installed", and the message Cargo gives
            // for that is `no such subcommand`, which sends people looking in the wrong
            // place.
            throw GradleException(
                """
                The Rust library ($profile) did not build.

                ${result.standardError.asText.get().trim()}

                If that says "no such subcommand: ndk", the build needs:
                  cargo install cargo-ndk
                  rustup target add ${abiTargets.values.joinToString(" ")}
                and ANDROID_NDK_HOME pointing at an installed NDK. See README.md.
                """.trimIndent()
            )
        }
    }
}

tasks.configureEach {
    if (name == "preBuild") {
        dependsOn(buildRust)
    }
}
