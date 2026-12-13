plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

// ---------------------------------------------------------------------------------
// Which architectures to build
// ---------------------------------------------------------------------------------
//
// Declared before `android { }` because a Kotlin build script initialises its
// top-level values in source order, and the `ndk { }` block below reads them.

val abiTargets = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "armeabi-v7a" to "armv7-linux-androideabi",
    "x86_64" to "x86_64-linux-android",
    "x86" to "i686-linux-android",
)

/**
 * Which ABIs to build. All four unless `-Ptrs80.abis=` narrows it.
 *
 * This matters more here than it would for a normal app. The native half is an *emulator*
 * — a cycle-accurate Z80, built for a release with `lto = "thin"` and `codegen-units = 1`,
 * and for a debug task with the dev profile, whose emulator crates are optimised all the
 * same — and a build of it takes minutes per architecture. Building all four to put the
 * result on one emulator, which needs exactly one, multiplies every edit-run cycle by four
 * for no benefit at all.
 *
 *     ./gradlew installDebug -Ptrs80.abis=x86_64      an Intel Mac's emulator
 *     ./gradlew installDebug -Ptrs80.abis=arm64-v8a   an Apple silicon emulator, or a phone
 *
 * Narrowing applies to whatever task it is given, a release one included, so it is never
 * passed to `bundleRelease`: a bundle with an ABI missing installs fine and then crashes on
 * the devices it left out, which is exactly the kind of mistake that reaches a store.
 * Narrowing is opt-in, per invocation, and never sticks.
 */
val wantedAbis: List<String> = (findProperty("trs80.abis") as String?)
    ?.split(',')
    ?.map { it.trim() }
    ?.filter { it.isNotEmpty() }
    ?.also { asked ->
        val unknown = asked - abiTargets.keys
        require(unknown.isEmpty()) {
            "unknown ABI(s) $unknown — this project builds ${abiTargets.keys}"
        }
    }
    ?: abiTargets.keys.toList()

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
        versionName = "0.3.2"

        ndk {
            // The four the Play Store serves. `armeabi-v7a` is still a third of the
            // installed base in some markets and the emulator runs perfectly well on it;
            // the two x86 ABIs are for the Android emulator and for Chromebooks.
            //
            // Narrowed by `-Ptrs80.abis=` during development — see `wantedAbis` below.
            abiFilters += wantedAbis
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            // The native library's symbols go into the bundle for the Play Console, which reads
            // a native crash with them; the library on the device is stripped all the same.
            ndk { debugSymbolLevel = "FULL" }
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
        // For the About block: the version and build it names are the ones set above.
        buildConfig = true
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
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.material3)

    testImplementation(libs.junit)

    debugImplementation(libs.androidx.compose.ui.tooling)
}

// ---------------------------------------------------------------------------------
// The Rust library
// ---------------------------------------------------------------------------------
//
// Built by `gradle/rust.gradle.kts`, which says how. It sees none of this script's values,
// so what it needs from them is handed over here.

extra["trs80.abis"] = wantedAbis
extra["trs80.rustTargets"] = wantedAbis.mapNotNull { abiTargets[it] }
extra["trs80.sdk"] = android.sdkDirectory
extra["trs80.minApi"] = checkNotNull(android.defaultConfig.minSdk) { "defaultConfig.minSdk is not set" }
apply(from = "../gradle/rust.gradle.kts")
