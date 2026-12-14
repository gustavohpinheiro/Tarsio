// Módulo do app Android TV do Tarsio.
//
// O build compila o núcleo Rust (iptv_ffi) com `cargo ndk` para as 4 ABIs e gera os bindings
// Kotlin com o `uniffi-bindgen` da própria crate. Use `-PskipRust` para pular as duas etapas
// (reaproveita jniLibs/ e os bindings já gerados).

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// Raiz do workspace Cargo e destinos dos artefatos nativos.
val cargoWorkspace: File = rootDir.resolve("../../codigo").canonicalFile
val jniLibsDir: File = file("src/main/jniLibs")
val bindingsDir = layout.buildDirectory.dir("generated/uniffi/kotlin")
val skipRust = project.hasProperty("skipRust")

// Android SDK/NDK usados pelo cargo-ndk (local.properties ou variáveis de ambiente).
val sdkDir: String = run {
    val lp = rootDir.resolve("local.properties")
    val fromFile = if (lp.exists()) {
        lp.readLines().firstOrNull { it.startsWith("sdk.dir=") }
            ?.substringAfter("=")?.replace("\\:", ":")?.replace("\\\\", "\\")
    } else null
    fromFile ?: System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT") ?: ""
}
val ndkVersion = "26.1.10909125"

// Lê a chave embutida do TMDb (`TARSIO_TMDB_KEY`) do ambiente de build, de `local.properties` ou de
// `.tarsio-local/*.env` na raiz do repositório. Nunca versionada e nunca impressa em logs.
fun readEmbeddedTmdbKey(): String {
    System.getenv("TARSIO_TMDB_KEY")?.trim()?.takeIf { it.isNotEmpty() }?.let { return it }
    val lp = rootDir.resolve("local.properties")
    if (lp.exists()) {
        lp.readLines()
            .firstOrNull { it.startsWith("TARSIO_TMDB_KEY=") }
            ?.substringAfter("=")?.trim()?.trim('"', '\'')
            ?.takeIf { it.isNotEmpty() }
            ?.let { return it }
    }
    val devDir = rootDir.resolve("../../../.tarsio-local")
    if (devDir.isDirectory) {
        val envFiles = devDir.listFiles { f -> f.isFile && f.name.endsWith(".env") }?.sortedBy { it.name }.orEmpty()
        for (file in envFiles) {
            for (raw in file.readLines()) {
                val line = raw.trim()
                if (line.isEmpty() || line.startsWith("#")) continue
                val eq = line.indexOf('=')
                if (eq > 0 && line.substring(0, eq).trim() == "TARSIO_TMDB_KEY") {
                    val v = line.substring(eq + 1).trim().trim('"', '\'')
                    if (v.isNotEmpty()) return v
                }
            }
        }
    }
    return ""
}

val embeddedTmdbKeyEscaped: String = readEmbeddedTmdbKey()
    .replace("\\", "\\\\")
    .replace("\"", "\\\"")
val relayUrlEscaped = (System.getenv("TARSIO_RELAY_URL") ?: "").trim().replace("\\", "\\\\").replace("\"", "\\\"")

android {
    namespace = "io.github.gustavohpinheiro.tarsio"
    compileSdk = 35
    ndkVersion = "26.1.10909125"

    defaultConfig {
        applicationId = "io.github.gustavohpinheiro.tarsio"
        minSdk = 23
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        buildConfigField("String", "TMDB_EMBEDDED_KEY", "\"$embeddedTmdbKeyEscaped\"")
        buildConfigField("String", "RELAY_URL", "\"$relayUrlEscaped\"")
        // As 4 ABIs: aparelhos reais (armv7/arm64) e emulador (x86/x86_64).
        ndk { abiFilters += listOf("armeabi-v7a", "arm64-v8a", "x86", "x86_64") }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets["main"].kotlin.srcDir(bindingsDir)

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
}

// Os tipos gerados pelo UniFFI (data classes) são tratados como estáveis pelo Compose: sem isso
// cada recomposição reavalia cartões/linhas inteiros por causa dos `var`/`List` dos bindings.
composeCompiler {
    stabilityConfigurationFile.set(layout.projectDirectory.file("compose_stability.conf"))
}

// ---------------------------------------------------------------- Rust (cargo-ndk)

val cargoNdkBuild = tasks.register<Exec>("cargoNdkBuild") {
    group = "rust"
    description = "Compila iptv_ffi para armeabi-v7a, arm64-v8a, x86 e x86_64 (cargo ndk)."
    workingDir = cargoWorkspace
    environment("ANDROID_HOME", sdkDir)
    environment("ANDROID_NDK_HOME", "$sdkDir/ndk/$ndkVersion")
    commandLine(
        "cargo", "ndk",
        "-t", "armeabi-v7a", "-t", "arm64-v8a", "-t", "x86", "-t", "x86_64",
        "-o", jniLibsDir.absolutePath,
        "build", "--release", "-p", "iptv_ffi", "--lib",
    )
    onlyIf { !skipRust }
}

val generateUniffiBindings = tasks.register<Exec>("generateUniffiBindings") {
    group = "rust"
    description = "Gera os bindings Kotlin do UniFFI a partir da biblioteca compilada."
    dependsOn(cargoNdkBuild)
    workingDir = cargoWorkspace
    // O binário `uniffi-bindgen` é da própria crate (feature `bindgen`); a biblioteca é lida só
    // pelos metadados, então qualquer ABI serve.
    commandLine(
        "cargo", "run", "-q", "-p", "iptv_ffi", "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
        "generate",
        "--library", jniLibsDir.resolve("arm64-v8a/libiptv_ffi.so").absolutePath,
        "--language", "kotlin",
        "--out-dir", bindingsDir.get().asFile.absolutePath,
        "--no-format",
    )
    onlyIf { !skipRust }
}

tasks.named("preBuild") { dependsOn(generateUniffiBindings) }

// ------------------------------------------------------------------- dependências

dependencies {
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.8.1")

    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.animation:animation")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.tv:tv-material:1.0.0")

    val media3 = "1.5.1"
    implementation("androidx.media3:media3-exoplayer:$media3")
    implementation("androidx.media3:media3-exoplayer-hls:$media3")
    implementation("androidx.media3:media3-exoplayer-dash:$media3")
    implementation("androidx.media3:media3-exoplayer-rtsp:$media3")
    implementation("androidx.media3:media3-ui:$media3")
    // Reprodução pela pilha OkHttp: permite DNS próprio (DoH/UDP) e redirecionamentos entre hosts.
    implementation("androidx.media3:media3-datasource-okhttp:$media3")
    val okhttp = "4.12.0"
    implementation("com.squareup.okhttp3:okhttp:$okhttp")
    implementation("com.squareup.okhttp3:okhttp-dnsoverhttps:$okhttp")
    implementation("com.google.zxing:core:3.5.3")
    // Aplica o perfil de classes quentes (baseline-prof.txt) na primeira execução (builds release).
    implementation("androidx.profileinstaller:profileinstaller:1.4.1")

    implementation("io.coil-kt:coil-compose:2.7.0")

    // Exigido pelos bindings UniFFI (Kotlin/JNA).
    implementation("net.java.dev.jna:jna:5.14.0@aar")

    testImplementation("junit:junit:4.13.2")
    testImplementation("com.squareup.okhttp3:mockwebserver:$okhttp")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.8.1")
}
