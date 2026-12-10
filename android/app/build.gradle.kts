import org.gradle.internal.os.OperatingSystem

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
 * — a cycle-accurate Z80 with `lto = "thin"` and `codegen-units = 1` — and a full
 * optimised build of it takes minutes per architecture. Building all four to put the
 * result on one emulator, which needs exactly one, multiplies every edit-run cycle by four
 * for no benefit at all.
 *
 *     ./gradlew installDebug -Ptrs80.abis=x86_64      an Intel Mac's emulator
 *     ./gradlew installDebug -Ptrs80.abis=arm64-v8a   an Apple silicon emulator, or a phone
 *
 * A release build is left alone deliberately: `bundleRelease` with an ABI missing produces
 * an app bundle that installs fine and then crashes on the devices it left out, which is
 * exactly the kind of mistake that reaches a store. Narrowing is opt-in, per invocation,
 * and never sticks.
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
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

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

fun exeName(stem: String): String =
    if (OperatingSystem.current().isWindows) "$stem.exe" else stem

/**
 * The directory holding a `cargo` that has `cargo-ndk` **beside it**.
 *
 * Not "a `cargo` on the PATH". A machine can easily have two Cargo homes — this one does —
 * and a `cargo` without `cargo-ndk` next to it fails with `no such subcommand: ndk`, which
 * reads as "the plugin is not installed" and sends people to `cargo install` when the real
 * problem is which of the two was found first. Requiring both in one directory is the
 * invariant that actually holds, and it is why this looks for a pair rather than a program.
 *
 * Also: Gradle runs inside a long-lived daemon, whose environment was frozen when it started.
 * So the PATH is *not* a reliable source here, and the explicit candidates come first — the
 * same places `rust/build-rust.sh` and `test.sh` look.
 */
fun cargoHome(): File? {
    val candidates = buildList {
        System.getenv("CARGO_HOME")?.let { add(File(it, "bin")) }
        add(File(System.getProperty("user.home"), ".cargo/bin"))
        add(File("/opt/homebrew/bin"))
        add(File("/usr/local/bin"))
        System.getenv("PATH")?.split(File.pathSeparator)?.forEach { add(File(it)) }
    }
    return candidates.firstOrNull { dir ->
        File(dir, exeName("cargo")).canExecute() && File(dir, exeName("cargo-ndk")).canExecute()
    }
}

/**
 * The NDK to build against, worked out rather than demanded from the environment.
 *
 * `ANDROID_NDK_HOME` used to be a prerequisite written down in the README. It need not be:
 * the SDK's location is already known (`local.properties`' `sdk.dir`, or `ANDROID_HOME`, both
 * of which `android.sdkDirectory` honours), and an installed NDK lives under it.
 *
 * Deliberately **not** `android.ndkVersion` / `android.ndkDirectory`. AGP compiles no native
 * code in this project — only `cargo-ndk` needs an NDK — and pinning `ndkVersion` makes AGP
 * insist on one exact version and fail on a machine that has a different one installed.
 * Scanning is both more permissive and more honest about what is required.
 */
fun ndkHome(sdk: File): File? {
    for (name in listOf("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK_HOME")) {
        val set = System.getenv(name) ?: continue
        if (File(set, "source.properties").isFile) return File(set)
    }
    val installed = File(sdk, "ndk").listFiles()
        ?.filter { File(it, "source.properties").isFile }
        ?: emptyList()
    // Component-wise and numeric, so 27.1.12297006 beats 9.x — which a string sort does not.
    fun parts(dir: File): List<Long> = dir.name.split('.').map { it.toLongOrNull() ?: -1L }
    val newest = installed.maxWithOrNull(
        Comparator { a, b ->
            val one = parts(a)
            val two = parts(b)
            for (i in 0 until maxOf(one.size, two.size)) {
                val order = one.getOrElse(i) { -1L }.compareTo(two.getOrElse(i) { -1L })
                if (order != 0) return@Comparator order
            }
            0
        }
    )
    if (newest != null) return newest
    val bundle = File(sdk, "ndk-bundle")
    return if (File(bundle, "source.properties").isFile) bundle else null
}

// Resolved here, at configuration time, and captured into the task's action below: reaching
// into `android { }` or the environment from inside a task action is what makes a build
// unable to use the configuration cache later.
val cargoBin = cargoHome()
val ndkDir = ndkHome(android.sdkDirectory)

val buildRust by tasks.registering {
    group = "build"
    description = "Builds the emulator's Rust library for each wanted Android ABI"

    // Part of the key, so narrowing the ABIs and widening them again actually rebuilds
    // rather than handing back a cached directory with one architecture in it.
    inputs.property("abis", wantedAbis)

    // Everything the output depends on: this crate and the emulator crates it uses.
    inputs.dir(rustDir)
    inputs.dir(layout.projectDirectory.dir("../../crates"))
    outputs.dir(jniLibsDir)

    doLast {
        // The release library unless only debug variants were asked for. `installDebug`,
        // `testDebugUnitTest` and the Run button get debug Rust, `clean installDebug` too;
        // a task named Release, or one that names no variant at all, gets release.
        //
        // The rule used to be release only if a task was *named* Release. `./gradlew
        // assemble` and `build` name neither and build the release APK as well, so that APK
        // was packaged with a debug library: the wrong panic strategy and a fraction of the
        // speed, in the one artefact where both matter.
        val asked = gradle.startParameter.taskNames
        val release = asked.any { it.contains("Release", true) } ||
            asked.none { it.contains("Debug", true) }
        val profile = if (release) "release" else "debug"
        val out = jniLibsDir.get().asFile
        out.mkdirs()

        if (cargoBin == null) {
            throw GradleException(
                """
                No `cargo` with `cargo-ndk` beside it was found.

                The Rust library is built by `cargo ndk`, so both have to live in the same
                directory — a `cargo` on its own fails with `no such subcommand: ndk`, which
                looks like a missing plugin and is usually a second Cargo home being found
                first. Looked in ${'$'}CARGO_HOME/bin, ~/.cargo/bin, /opt/homebrew/bin,
                /usr/local/bin and every PATH entry.

                  cargo install cargo-ndk
                  rustup target add ${wantedAbis.mapNotNull { abiTargets[it] }.joinToString(" ")}
                """.trimIndent()
            )
        }
        if (ndkDir == null) {
            throw GradleException(
                """
                No NDK was found under ${android.sdkDirectory}/ndk.

                Nothing needs to be exported — the build works the SDK's location out from
                `local.properties` or ${'$'}ANDROID_HOME and takes the newest NDK installed
                under it. There simply is not one. Install it from Android Studio, or:

                  sdkmanager --install "ndk;27.1.12297006"
                """.trimIndent()
            )
        }

        logger.lifecycle("building the emulator for ${wantedAbis.joinToString(", ")} ($profile)")
        logger.lifecycle("  cargo: ${File(cargoBin, exeName("cargo")).absolutePath}")
        logger.lifecycle("  ndk:   ${ndkDir.absolutePath}")
        val args = mutableListOf("ndk")
        wantedAbis.forEach { args += listOf("-t", it) }
        // --locked, as CI builds the crate: a lockfile that has fallen behind is an error to
        // fix and commit, not something for a Gradle build to rewrite on the way past.
        args += listOf("-o", out.absolutePath, "--platform", "26", "build", "--locked")
        if (release) args += "--release"

        val result = providers.exec {
            workingDir = rustDir.asFile
            // The absolute cargo, not the name: see `cargoHome()` for why the PATH cannot be
            // trusted to pick between two Cargo homes.
            commandLine = listOf(File(cargoBin, exeName("cargo")).absolutePath) + args
            // Set on this process rather than asked of the developer's shell. `environment`
            // changes one key and leaves the rest inherited.
            environment("ANDROID_NDK_HOME", ndkDir.absolutePath)
            environment(
                "PATH",
                cargoBin.absolutePath + File.pathSeparator + (System.getenv("PATH") ?: "")
            )
            isIgnoreExitValue = true
        }
        val code = result.result.get().exitValue
        if (code != 0) {
            // Said plainly, with what was actually used. Missing tools are caught above, so
            // a failure here is the compiler's, and the two paths are what a reader needs in
            // order to tell a wrong NDK from broken Rust.
            throw GradleException(
                """
                The Rust library ($profile) did not build.

                ${result.standardError.asText.get().trim()}

                cargo: ${File(cargoBin, exeName("cargo")).absolutePath}
                ndk:   ${ndkDir.absolutePath}

                If it names a missing target:
                  rustup target add ${wantedAbis.mapNotNull { abiTargets[it] }.joinToString(" ")}
                """.trimIndent()
            )
        }
        // A build that succeeded may still have had something to say. Cargo's output is
        // captured so that a failure can quote it, and until now a success threw it away:
        // a compiler warning in this crate was printed nowhere, by anything.
        val said = result.standardError.asText.get()
        if (said.lineSequence().any { it.startsWith("warning") }) {
            logger.warn(said.trim())
        }
    }
}

tasks.configureEach {
    if (name == "preBuild") {
        dependsOn(buildRust)
    }
}
