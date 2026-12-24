import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

val repoRoot: File = rootDir.parentFile

// The same version as the CLI and desktop app: NUT_VERSION if set, else from the Git tags.
val appVersion: Provider<String> = providers.environmentVariable("NUT_VERSION")
    .map { it.trim().removePrefix("v") }
    .filter { it.isNotEmpty() }
    .orElse(
        providers.exec {
            workingDir = repoRoot
            commandLine("bash", "scripts/compute-version.sh")
        }.standardOutput.asText.map { it.trim() },
    )

// Android only installs an update if this number is greater. 1.2.3-rc4 is 1020304, and 1.2.3
// itself 1020399, so that it comes after its release candidates. Development builds end in 00.
fun versionCodeOf(version: String): Int {
    val (major, minor, patch) = version.substringBefore("-").split(".").map(String::toInt)
    val suffix = version.substringAfter("-", "")
    val build = when {
        suffix.isEmpty() -> 99
        else -> Regex("\\d+$").find(suffix)?.value?.toInt() ?: 0
    }
    require(minor < 100 && patch < 100 && (suffix.isEmpty() || build < 99)) {
        "Version $version does not fit into a version code"
    }
    return ((major * 100 + minor) * 100 + patch) * 100 + build
}

// The release key, if there is one: see docs/releasing.md. Without it, release builds are
// not signed, as F-Droid wants them.
val releaseKeystore: String? = providers.environmentVariable("NUT_ANDROID_KEYSTORE").orNull
    ?.takeIf { it.isNotEmpty() }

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
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        versionName = appVersion.get()
        versionCode = versionCodeOf(appVersion.get())
        // JNA brings more ABIs, on which the app would install but not start.
        ndk { abiFilters += rustAbis }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = File(releaseKeystore)
                storePassword = providers.environmentVariable("NUT_ANDROID_KEYSTORE_PASSWORD").get()
                keyAlias = providers.environmentVariable("NUT_ANDROID_KEY_ALIAS").get()
                keyPassword = providers.environmentVariable("NUT_ANDROID_KEY_PASSWORD").get()
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release")
            // The commit is not needed, and differs between a tag and a copy of its source.
            vcsInfo.include = false
        }
    }

    dependenciesInfo {
        // A block only Google can read, which F-Droid refuses.
        includeInApk = false
        includeInBundle = false
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

composeCompiler {
    // For reading obfuscated stack traces, and these are not obfuscated.
    includeComposeMappingFile = false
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
