# Sourced, never run, by `android/test.sh`, `ios/test.sh` and `ios/rust/build-rust.sh`: puts a
# `cargo` on the PATH when the one they inherited has none.
#
# Cargo is usually not on the PATH a launcher or a build phase inherits (Xcode does not read a
# login shell's profile), and this is the single most common reason those scripts fail. So look
# where it actually lives: `$CARGO_HOME/bin` when that is set, then rustup's default home and
# the two Homebrew prefixes. Gradle's build looks in the same places (`android/gradle/rust.gradle.kts`).
# Each script says for itself what to do when there is still none.
if ! command -v cargo >/dev/null 2>&1; then
    for candidate in ${CARGO_HOME:+"$CARGO_HOME/bin"} "$HOME/.cargo/bin" "/opt/homebrew/bin" "/usr/local/bin"; do
        if [ -x "$candidate/cargo" ]; then
            PATH="$candidate:$PATH"
            export PATH
            break
        fi
    done
fi
