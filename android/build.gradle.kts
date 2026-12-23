plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.compose) apply false
}

buildscript {
    dependencies {
        // The Android plugin brings its own, older Kotlin; the Compose plugin needs this one.
        classpath(libs.kotlin.gradle.plugin)
    }
}
