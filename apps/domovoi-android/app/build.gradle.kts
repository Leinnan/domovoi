plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.roborazzi)
}

val domovoiAbi = providers.gradleProperty("domovoiAbi").orNull?.takeUnless { it == "all" }
require(domovoiAbi == null || domovoiAbi in setOf("arm64-v8a", "x86_64")) {
    "domovoiAbi must be all, arm64-v8a, or x86_64"
}

// The app carries the workspace's version (`[workspace.package]` in the root Cargo.toml), as the
// server and the other apps do. The store's build number follows from it (0.1.0 is 100, 1.2.3 is
// 10203) unless a build gives its own: -PdomovoiVersionCode=… or DOMOVOI_VERSION_CODE.
val workspaceVersion: String = rootProject.file("../../Cargo.toml").readLines()
    .dropWhile { it.trim() != "[workspace.package]" }
    .firstNotNullOfOrNull { Regex("""^version\s*=\s*"([^"]+)"""").find(it.trim())?.groupValues?.get(1) }
    ?: error("no [workspace.package] version in the root Cargo.toml")
val workspaceVersionCode: Int = (providers.gradleProperty("domovoiVersionCode").orNull ?: System.getenv("DOMOVOI_VERSION_CODE"))?.toInt()
    ?: workspaceVersion.substringBefore('-').split('.').map { it.toInt() }.let { (major, minor, patch) -> major * 10_000 + minor * 100 + patch }

// The release key, from the environment: a keystore's path and its passwords never live in the
// repository. Without them a release build is signed with the debug key, which installs on a
// device or an emulator but is no build to publish.
val releaseKeystore: String? = System.getenv("DOMOVOI_KEYSTORE")?.takeIf { it.isNotEmpty() }

android {
    namespace = "com.crayen.domovoi"
    compileSdk = 37
    ndkVersion = "29.0.13846066"

    defaultConfig {
        applicationId = "com.crayen.domovoi"
        minSdk = 29
        targetSdk = 36
        versionCode = workspaceVersionCode
        versionName = workspaceVersion
        if (domovoiAbi != null) ndk.abiFilters.add(domovoiAbi)
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("DOMOVOI_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("DOMOVOI_KEY_ALIAS")
                // A PKCS12 keystore has one password for both.
                keyPassword = System.getenv("DOMOVOI_KEY_PASSWORD") ?: System.getenv("DOMOVOI_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            // R8 shrinks and renames; what it must leave alone is in proguard-rules.pro.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging {
        // The core's debug symbols stay out of the APK.
        jniLibs.keepDebugSymbols.clear()
    }
    testOptions {
        unitTests.isReturnDefaultValues = true
        // The screenshot tests draw real screens (Robolectric), which read the app's resources.
        unitTests.isIncludeAndroidResources = true
    }
}

composeCompiler {
    stabilityConfigurationFiles.add(rootProject.layout.projectDirectory.file("compose-stability.conf"))
}

// The screens as last recorded (`just android-screenshots`), which
// `just android-test` compares what is drawn now against.
roborazzi {
    outputDir.set(file("src/test/screenshots"))
}

kotlin {
    jvmToolchain(17)
    compilerOptions {
        optIn.add("kotlin.ExperimentalUnsignedTypes")
        optIn.add("androidx.compose.material3.ExperimentalMaterial3Api")
        optIn.add("androidx.compose.material3.adaptive.ExperimentalMaterial3AdaptiveApi")
        optIn.add("androidx.compose.foundation.layout.ExperimentalLayoutApi")
    }
}

dependencies {
    implementation(project(":shared"))

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.coroutines.android)

    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.compose.material.icons)
    implementation(libs.compose.adaptive)
    implementation(libs.compose.adaptive.layout)
    implementation(libs.compose.adaptive.navigation3)
    implementation(libs.compose.navigation.suite)
    implementation(libs.navigation3.runtime)
    implementation(libs.navigation3.ui)
    implementation(libs.coil.compose)
    implementation(libs.coil.okhttp)
    implementation(libs.coil.svg)
    debugImplementation(libs.compose.ui.tooling)

    implementation(libs.okhttp)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.mlkit.barcode)
    implementation(libs.zxing.core)
    implementation(libs.unifiedpush.connector)
    implementation(libs.glance.appwidget)
    implementation(libs.glance.material3)
    implementation(libs.androidx.work.runtime.ktx)

    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    testImplementation(libs.okhttp.mockwebserver)
    testImplementation(libs.org.json)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
}
