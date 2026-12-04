import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

val signingKeys = mapOf(
    "storeFile" to "GLASSMAIL_KEYSTORE",
    "storePassword" to "GLASSMAIL_KEYSTORE_PASSWORD",
    "keyAlias" to "GLASSMAIL_KEY_ALIAS",
    "keyPassword" to "GLASSMAIL_KEY_PASSWORD",
)
val signingFile = rootProject.file("keystore.properties")
val signingEnvironment = signingKeys.mapValues { (_, env) ->
    providers.environmentVariable(env).orNull?.takeIf { it.isNotBlank() }
}
val signing = when {
    signingEnvironment.values.any { it != null } -> signingEnvironment
    signingFile.isFile -> {
        val properties = Properties().apply { signingFile.inputStream().use { load(it) } }
        signingKeys.mapValues { (key, _) -> properties.getProperty(key)?.takeIf { it.isNotBlank() } }
    }
    else -> null
}
if (signing != null) {
    val missing = signing.filterValues { it == null }.keys
    require(missing.isEmpty()) { "Incomplete glassmail release signing configuration: missing $missing" }
}

android {
    compileSdk = 36
    ndkVersion = "28.2.13676358"
    namespace = "io.github.qwerpik.glassmail"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "io.github.qwerpik.glassmail"
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "7000").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "0.7.0")
    }
    signingConfigs {
        if (signing != null) {
            create("release") {
                storeFile = rootProject.file(signing.getValue("storeFile")!!)
                storePassword = signing.getValue("storePassword")
                keyAlias = signing.getValue("keyAlias")
                keyPassword = signing.getValue("keyPassword")
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isMinifyEnabled = false
        }
        getByName("release") {
            signingConfig = signingConfigs.findByName("release")
            // Tauri and PlatformPlugin resolve classes and methods through JNI.
            optimization {
                enable = false
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

repositories {
    maven {
        url = uri("https://raw.githubusercontent.com/rustls/rustls-platform-verifier/maven-archive/android-release-support/maven/")
        content { includeModule("org.rustls", "rustls-platform-verifier") }
    }
}

val verifierVersion = providers.fileContents(layout.projectDirectory.file("../../../../Cargo.lock")).asText.map { lock ->
    Regex("""name = "rustls-platform-verifier-android"\s+version = "([^"]+)"""").find(lock)?.groupValues?.get(1)
        ?: error("rustls-platform-verifier-android missing from Cargo.lock")
}

dependencies {
    implementation(verifierVersion.map { "org.rustls:rustls-platform-verifier:$it" })
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
