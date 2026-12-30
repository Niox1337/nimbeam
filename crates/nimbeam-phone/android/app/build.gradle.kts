import groovy.json.JsonSlurper
import java.util.Properties

plugins {
    id("com.android.application")
}

// The Cargo workspace this project packages, and the package in it to build.
val workspace = rootDir.resolve("../../..")
val rustPackage = "nimbeam-phone"
val abis = providers.gradleProperty("nimbeam.abis").get().split(',').map(String::trim)
val minimumSdk = 26
val appVersion = Regex("(?m)^version = \"(\\d+)\\.(\\d+)\\.(\\d+)\"")
    .find(providers.fileContents(layout.projectDirectory.file("../../../../Cargo.toml")).asText.get())!!
    .groupValues.drop(1).map(String::toInt)

// CPUI's activity and input view come as Java source in the cpui crate, wherever Cargo keeps it.
val cpuiJava = providers.exec {
    workingDir = workspace
    commandLine("cargo", "metadata", "--format-version", "1")
}.standardOutput.asText.get().let { metadata ->
    @Suppress("UNCHECKED_CAST")
    val packages = (JsonSlurper().parseText(metadata) as Map<String, Any>)["packages"] as List<Map<String, Any>>
    val manifest = packages.first { it["name"] == "cpui" }["manifest_path"] as String
    File(manifest).resolveSibling("android/java")
}

val rustLibraries = layout.buildDirectory.dir("rust").get().asFile

// Release signing reads `keystore.properties` beside this project when it exists:
// storeFile, storePassword, keyAlias and keyPassword. Never commit that file.
val keystore = rootDir.resolve("keystore.properties").takeIf(File::exists)?.let { file ->
    Properties().apply { file.inputStream().use { load(it) } }
}

android {
    namespace = "dev.nimbeam.phone"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.nimbeam.phone"
        minSdk = minimumSdk
        targetSdk = 36
        versionCode = appVersion[0] * 1_000_000 + appVersion[1] * 1_000 + appVersion[2]
        versionName = appVersion.joinToString(".")
        ndk {
            abiFilters += abis
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    sourceSets {
        getByName("main") {
            java.srcDir(cpuiJava)
            jniLibs.srcDir(rustLibraries)
        }
    }

    signingConfigs {
        keystore?.let { properties ->
            create("release") {
                storeFile = rootDir.resolve(properties.getProperty("storeFile"))
                storePassword = properties.getProperty("storePassword")
                keyAlias = properties.getProperty("keyAlias")
                keyPassword = properties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            // Nothing to shrink: the app is one native library and a few classes.
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }
}

// Builds the Rust library for each ABI with cargo-ndk, which points Cargo at the NDK's linker,
// into the directory the packaging reads native libraries from.
val cargoBuild = tasks.register<Exec>("cargoBuild") {
    workingDir = workspace
    environment("ANDROID_NDK_HOME", androidComponents.sdkComponents.ndkDirectory.get().asFile.path)
    commandLine(
        listOf("cargo", "ndk") +
            abis.flatMap { listOf("--target", it) } +
            listOf("--platform", minimumSdk.toString(), "--output-dir", rustLibraries.path) +
            listOf("build", "--release", "--lib", "--package", rustPackage),
    )
    // Cargo decides what is out of date.
    outputs.upToDateWhen { false }
}

tasks.named("preBuild") {
    dependsOn(cargoBuild)
}
