import org.gradle.internal.os.OperatingSystem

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
//
// Applied from `app/build.gradle.kts`. A script applied that way sees neither that script's
// values nor the types of the `android { }` block, so the app hands over what it decides as
// extra properties: the ABIs to build, their Rust targets, the SDK and the oldest API level.

val wantedAbis: List<String> = (extra["trs80.abis"] as List<*>).map { it as String }
val rustTargets: List<String> = (extra["trs80.rustTargets"] as List<*>).map { it as String }
val sdk = extra["trs80.sdk"] as File
// The oldest Android the app installs on, which is the API level the library is linked for:
// the app's `defaultConfig.minSdk`, where `--platform` repeated it.
val minApi = extra["trs80.minApi"] as Int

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
// into the environment from inside a task action is what makes a build unable to use the
// configuration cache later.
val cargoBin = cargoHome()
val ndkDir = ndkHome(sdk)

val buildRust by tasks.registering {
    group = "build"
    description = "Builds the emulator's Rust library for each wanted Android ABI"

    // Part of the key, so narrowing the ABIs and widening them again actually rebuilds
    // rather than handing back a cached directory with one architecture in it.
    inputs.property("abis", wantedAbis)
    inputs.property("minApi", minApi)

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
                  rustup target add ${rustTargets.joinToString(" ")}
                """.trimIndent()
            )
        }
        if (ndkDir == null) {
            throw GradleException(
                """
                No NDK was found under $sdk/ndk.

                Nothing needs to be exported — the build works the SDK's location out from
                `local.properties` or ${'$'}ANDROID_HOME and takes the newest NDK installed
                under it. There simply is not one. Install it from Android Studio, or:

                  sdkmanager --install "ndk;27.1.12297006"
                """.trimIndent()
            )
        }

        logger.lifecycle(
            "building the emulator for ${wantedAbis.joinToString(", ")} ($profile, API $minApi and up)"
        )
        logger.lifecycle("  cargo: ${File(cargoBin, exeName("cargo")).absolutePath}")
        logger.lifecycle("  ndk:   ${ndkDir.absolutePath}")
        val args = mutableListOf("ndk")
        wantedAbis.forEach { args += listOf("-t", it) }
        // --locked, as CI builds the crate: a lockfile that has fallen behind is an error to
        // fix and commit, not something for a Gradle build to rewrite on the way past.
        args += listOf("-o", out.absolutePath, "--platform", minApi.toString(), "build", "--locked")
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
                  rustup target add ${rustTargets.joinToString(" ")}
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
