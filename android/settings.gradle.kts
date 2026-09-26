pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    // The build must not reach for a repository a module declared for itself: one
    // module quietly pulling from somewhere else is how a supply chain gets a hole in
    // it, and this is the setting that makes that a build failure rather than a
    // surprise in the APK.
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "TRS-80 Model I"
include(":app")
