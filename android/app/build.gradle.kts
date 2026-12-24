import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

val repoRoot: File = rootDir.parentFile

// The same version as the CLI and desktop app, from the Git tags.
val appVersion: Provider<String> = providers.exec {
    workingDir = repoRoot
    commandLine("bash", "scripts/compute-version.sh")
}.standardOutput.asText.map { it.trim() }

// The ABIs the Rust library is built for; -Pnut.abis=arm64-v8a builds just one.
val rustAbis: List<String> = providers.gradleProperty("nut.abis").map { it.split(",") }
    .getOrElse(listOf("arm64-v8a", "armeabi-v7a", "x86_64"))

android {
    namespace = "me.majinnaibu.nextcloudfoldersync"
    compileSdk = 37
    ndkVersion = "28.2.13676358" // as in scripts/build-android.sh

    defaultConfig {
        applicationId = "me.majinnaibu.NextcloudFolderSync"
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        versionName = appVersion.get()
        // JNA brings more ABIs, on which the app would install but not start.
        ndk { abiFilters += rustAbis }
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(libs.kotlinx.coroutines.android)
    implementation(variantOf(libs.jna) { artifactType("aar") })
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.browser)
    implementation(libs.androidx.datastore.preferences)
    implementation(libs.androidx.work.runtime)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.material3)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.jna) // the plain jar has the desktop native code

    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.work.testing)
}

// --- Rust ---

/** Builds the mobile_ffi crate for Android and generates its Kotlin bindings. */
@DisableCachingByDefault(because = "Cargo has its own cache")
abstract class BuildRustTask @Inject constructor(
    private val execOperations: ExecOperations,
    private val fileOperations: FileSystemOperations,
) : DefaultTask() {
    @get:Internal
    abstract val script: RegularFileProperty

    @get:Input
    abstract val abis: ListProperty<String>

    @get:OutputDirectory
    abstract val jniLibs: DirectoryProperty

    @get:OutputDirectory
    abstract val bindings: DirectoryProperty

    @TaskAction
    fun build() {
        val work = temporaryDir
        fileOperations.delete { delete(work) }
        execOperations.exec {
            commandLine(listOf("bash", script.get().asFile.path, "--out", work.path) + abis.get())
        }
        fileOperations.sync {
            from(work.resolve("jniLibs"))
            into(jniLibs)
        }
        fileOperations.sync {
            from(work.resolve("kotlin"))
            into(bindings)
        }
    }
}

val buildRust = tasks.register<BuildRustTask>("buildRust") {
    group = "build"
    description = "Builds the Rust library and Kotlin bindings (-Pnut.abis=arm64-v8a for one ABI)."
    script = repoRoot.resolve("scripts/build-android.sh")
    abis = rustAbis
    // Cargo knows best what needs rebuilding, and is quick when nothing does.
    outputs.upToDateWhen { false }
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(buildRust, BuildRustTask::jniLibs)
        variant.sources.kotlin?.addGeneratedSourceDirectory(buildRust, BuildRustTask::bindings)
    }
}

// Unit tests run on this computer, so they need the library built for it.
val buildRustForHost = tasks.register<Exec>("buildRustForHost") {
    workingDir = repoRoot
    // Android Studio on macOS starts without the shell's PATH.
    val path = "PATH=\"\$PATH:\${CARGO_HOME:-\$HOME/.cargo}/bin\""
    commandLine("bash", "-c", "$path cargo build --lib -p mobile_ffi")
}

val cargoTargetDir: Provider<String> = providers.environmentVariable("CARGO_TARGET_DIR")
    .orElse(repoRoot.resolve("target").path)

tasks.withType<Test>().configureEach {
    dependsOn(buildRustForHost)
    systemProperty("jna.library.path", "${cargoTargetDir.get()}/debug")
}
