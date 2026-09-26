// The root build script deliberately declares no plugins of its own: everything is in
// `:app`, and the versions are in `gradle/libs.versions.toml` so there is one place to
// change them.
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.android) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
