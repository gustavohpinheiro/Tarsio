// Copyright (C) 2026 gustavohpinheiro
// SPDX-License-Identifier: GPL-3.0-or-later

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Properties
import java.util.zip.ZipFile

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
val webShellAssetsDir: File = layout.buildDirectory.dir("generated/webshell-assets").get().asFile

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

// Sem TARSIO_RELAY_URL no ambiente, lê `.tarsio-local/relay.env` na raiz do repositório (fora do Git;
// chave TARSIO_RELAY_URL ou VITE_RELAY_URL). O valor nunca é impresso.
val relayFromFile: String = run {
    val f = rootDir.resolve("../../.tarsio-local/relay.env").normalize()
    if (!f.exists()) "" else f.readLines().map { it.trim() }
        .filter { it.isNotEmpty() && !it.startsWith("#") && it.contains("=") }
        .associate { it.substringBefore("=").trim() to it.substringAfter("=").trim().trim { c -> c == '"' || c == '\'' } }
        .let { it["TARSIO_RELAY_URL"] ?: it["VITE_RELAY_URL"] ?: "" }
}
val relayUrlEscaped = (System.getenv("TARSIO_RELAY_URL")?.takeIf { it.isNotBlank() } ?: relayFromFile).trim().replace("\\", "\\\\").replace("\"", "\\\"")

// Dados de assinatura do release: variáveis de ambiente têm prioridade sobre `keystore.properties`.
class ReleaseSigning(val storeFile: String, val storePassword: String, val keyAlias: String, val keyPassword: String)

val releaseSigning: ReleaseSigning? = run {
    val props = Properties()
    val propsFile = rootDir.resolve("keystore.properties")
    if (propsFile.exists()) propsFile.inputStream().use { props.load(it) }
    fun valor(env: String, chave: String): String? =
        (System.getenv(env) ?: props.getProperty(chave))?.trim()?.takeIf { it.isNotEmpty() }
    val arquivo = valor("TARSIO_KEYSTORE_FILE", "storeFile")
    val senha = valor("TARSIO_KEYSTORE_PASSWORD", "storePassword")
    val alias = valor("TARSIO_KEY_ALIAS", "keyAlias")
    // A senha da chave é a do keystore quando não informada (padrão do keytool em PKCS12).
    val senhaChave = valor("TARSIO_KEY_PASSWORD", "keyPassword") ?: senha
    if (arquivo != null && senha != null && alias != null && senhaChave != null) {
        ReleaseSigning(arquivo, senha, alias, senhaChave)
    } else null
}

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
        buildConfigField("String", "RELAY_URL", "\"$relayUrlEscaped\"")
    }

    // Assinatura de release: segredos só por variáveis de ambiente ou `keystore.properties` (ignorado
    // pelo git). Sem nenhum dos dois o release sai SEM assinatura (veja o README).
    signingConfigs {
        if (releaseSigning != null) {
            create("release") {
                storeFile = rootDir.resolve(releaseSigning.storeFile).canonicalFile
                storePassword = releaseSigning.storePassword
                keyAlias = releaseSigning.keyAlias
                keyPassword = releaseSigning.keyPassword
            }
        }
    }

    flavorDimensions += "edition"
    productFlavors {
        create("gms") {
            dimension = "edition"
        }
        create("foss") {
            dimension = "edition"
        }
    }

    buildTypes {
        debug {
            // Debug/emulador: as 4 ABIs (x86 e x86_64 só rodam em emulador).
            ndk { abiFilters += listOf("armeabi-v7a", "arm64-v8a", "x86", "x86_64") }
        }
        release {
            // R8 só com `-Pminificar` (ainda sem a bateria completa de testes em release).
            isMinifyEnabled = project.hasProperty("minificar")
            isShrinkResources = project.hasProperty("minificar")
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // Loja: só aparelhos reais. O libjnidispatch.so x86_64 do JNA 5.14.0 está alinhado a 4 KB e
            // o Google Play exige 16 KB nas libs de 64 bits (veja o README, "Alinhamento de 16 KB").
            ndk { abiFilters += listOf("armeabi-v7a", "arm64-v8a") }
            signingConfig = when {
                releaseSigning != null -> signingConfigs.getByName("release")
                project.hasProperty("assinarReleaseComDebug") -> {
                    logger.warn("ATENÇÃO: release assinado com a chave de DEBUG (só para teste local; a loja recusa).")
                    signingConfigs.getByName("debug")
                }
                else -> {
                    logger.warn("Release SEM assinatura: defina TARSIO_KEYSTORE_* ou keystore.properties (veja o README).")
                    null
                }
            }
        }
        // MEDIÇÃO: como o release (R8, não depurável), mas só x86 (emulador), assinado com a chave de
        // debug local e com os parâmetros de teste do casco fino (src/debug). Nunca é publicado.
        create("medicao") {
            initWith(getByName("release"))
            isMinifyEnabled = true
            isShrinkResources = true
            isDebuggable = false
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
            ndk { abiFilters.clear(); abiFilters += listOf("x86") }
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
    sourceSets.maybeCreate("medicao").kotlin.srcDir("src/debug/kotlin")
    // Protótipo WebView: o build web (apps/tizen_web/dist) é copiado para assets/web (veja syncWebShellAssets).
    sourceSets["main"].assets.srcDir(webShellAssetsDir)

    // O lint vital do release baixa o `lint-gradle`, ausente do cache offline; sem isso `assembleRelease`
    // e `bundleRelease` não rodam com `--offline`. Rode `./gradlew lint` com rede quando quiser a análise.
    lint {
        checkReleaseBuilds = false
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
        unitTests.isIncludeAndroidResources = true
        unitTests.all {
            // o TLS (Conscrypt) sob o Robolectric lê campos internos de `java.net`
            it.jvmArgs("--add-opens=java.base/java.net=ALL-UNNAMED")
            if (gradle.startParameter.isOffline) {
                val base = File(System.getProperty("user.home"), ".m2/repository/org/robolectric/android-all-instrumented")
                val jarDir = if (base.isDirectory) {
                    base.walkTopDown().firstOrNull { f ->
                        f.isFile && f.name.startsWith("android-all-instrumented-15-") && f.name.endsWith(".jar")
                    }?.parentFile
                } else null
                if (jarDir != null) {
                    it.systemProperty("robolectric.offline", "true")
                    it.systemProperty("robolectric.dependency.dir", jarDir.absolutePath)
                }
            }
        }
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

// ------------------------------------------------- protótipo WebView (interface web nos assets)

// Copia `apps/tizen_web/dist` (gerado por `npm run build`) para `assets/web/`. Sem o `dist` o app Compose
// compila igual (a Activity web só mostraria uma página vazia). Não roda o npm: gere o dist antes.
val syncWebShellAssets = tasks.register<Sync>("syncWebShellAssets") {
    group = "webshell"
    description = "Copia o build web (apps/tizen_web/dist) para os assets do protótipo WebView."
    from(rootDir.resolve("../tizen_web/dist"))
    into(webShellAssetsDir.resolve("web"))
}
tasks.matching { it.name.matches(Regex("merge.*Assets")) }.configureEach { dependsOn(syncWebShellAssets) }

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

    val media3 = providers.gradleProperty("tarsio.media3Version").get()
    implementation("androidx.media3:media3-exoplayer:$media3")
    implementation("androidx.media3:media3-exoplayer-hls:$media3")
    implementation("androidx.media3:media3-exoplayer-dash:$media3")
    implementation("androidx.media3:media3-exoplayer-rtsp:$media3")
    implementation("androidx.media3:media3-ui:$media3")
    // filtro de imagem do player (ExoPlayer.setVideoEffects)
    implementation("androidx.media3:media3-effect:$media3")
    // Reprodução pela pilha OkHttp: permite DNS próprio (DoH/UDP) e redirecionamentos entre hosts.
    implementation("androidx.media3:media3-datasource-okhttp:$media3")
    // AC-3/E-AC-3/DTS por software. Extensão `decoder_ffmpeg` do AndroidX Media3 1.5.1
    // (Apache-2.0) ligada à biblioteca dinâmica `libffmpegJNI.so` compilada do FFmpeg 6.0.1 em LGPL-2.1-or-later
    // por `tools/compilar_ffmpeg_android.py`. Os dois flavors levam a extensão; `TarsioRenderersFactory` a liga.
    // Versão e licenças entram em THIRD_PARTY_NOTICES.md pelo `tools/gerar_third_party_notices.py`.
    implementation(project(":decoder_ffmpeg"))
    // Chromecast: CastPlayer do Media3 + Play Services Cast Framework (proprietário) só no flavor `gms`.
    // O flavor `foss` não inclui dependências proprietárias e usa `UnavailableCastGateway`.
    "gmsImplementation"("androidx.media3:media3-cast:$media3")
    "gmsImplementation"("com.google.android.gms:play-services-cast-framework:21.5.0")
    // Superclasse AppCompatDialog do MediaRouteChooserDialog (já vem no runtime pelo mediarouter).
    "gmsImplementation"("androidx.appcompat:appcompat:1.6.1")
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
    testImplementation("org.robolectric:robolectric:4.14.1")
    // `org.json` real nos testes de unidade (o android.jar de teste só tem stubs).
    testImplementation("org.json:json:20240303")
    testImplementation("com.squareup.okhttp3:mockwebserver:$okhttp")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.8.1")
}

// ----------------------------------------------------- alinhamento de 16 KB das libs nativas

// Lê os cabeçalhos ELF de TODAS as .so de um APK/AAB e falha se algum segmento LOAD de 64 bits
// tiver alinhamento (p_align) menor que 16 KB, exigência do Google Play (veja o README).
// Libs de 32 bits (armeabi-v7a/x86) não têm essa exigência e só são listadas.
// Arquivos conferidos: os de `-PalvoNativo=<caminho>` (separados por `;`) ou, por padrão, os
// APKs e AABs de release gerados em `app/build/outputs`.
val verificarAlinhamentoNativo = tasks.register("verificarAlinhamentoNativo") {
    group = "verification"
    description = "Falha se alguma .so de 64 bits do APK/AAB de release tiver LOAD alinhado a menos de 16 KB."
    val alvoExplicito = providers.gradleProperty("alvoNativo")
    val saidas = layout.buildDirectory
    val raiz = rootDir
    doLast {
        val minimo = 16L * 1024
        val alvos: List<File> = alvoExplicito.orNull?.split(";")?.filter { it.isNotBlank() }?.map { raiz.resolve(it.trim()) }
            ?: listOf("outputs/apk", "outputs/bundle").flatMap { base ->
                saidas.dir(base).get().asFile.walkTopDown()
                    .filter { f -> f.isFile && (f.extension == "apk" || f.extension == "aab") && f.parentFile.name.contains("release", ignoreCase = true) }
                    .toList()
            }
        if (alvos.isEmpty()) throw GradleException("Nenhum APK/AAB de release encontrado para verificar (rode assembleRelease/bundleRelease).")
        val falhas = mutableListOf<String>()
        for (alvo in alvos) {
            if (!alvo.isFile) throw GradleException("Arquivo não encontrado: $alvo")
            var libs64 = 0
            var libsTotal = 0
            ZipFile(alvo).use { zip ->
                for (entrada in zip.entries().asSequence().filter { !it.isDirectory && it.name.endsWith(".so") }) {
                    libsTotal++
                    val b = zip.getInputStream(entrada).use { it.readBytes() }
                    val ok = b.size >= 64 && b[0] == 0x7f.toByte() && b[1] == 'E'.code.toByte() &&
                        b[2] == 'L'.code.toByte() && b[3] == 'F'.code.toByte()
                    if (!ok) { falhas += "${alvo.name}: ${entrada.name} não é ELF"; continue }
                    val classe64 = b[4].toInt() == 2
                    val bb = ByteBuffer.wrap(b).order(
                        if (b[5].toInt() == 2) ByteOrder.BIG_ENDIAN else ByteOrder.LITTLE_ENDIAN,
                    )
                    val phoff = if (classe64) bb.getLong(0x20) else bb.getInt(0x1C).toLong() and 0xffffffffL
                    val phentsize = bb.getShort(if (classe64) 0x36 else 0x2A).toInt() and 0xffff
                    val phnum = bb.getShort(if (classe64) 0x38 else 0x2C).toInt() and 0xffff
                    var menor = Long.MAX_VALUE
                    for (i in 0 until phnum) {
                        val p = (phoff + i.toLong() * phentsize).toInt()
                        if (bb.getInt(p) != 1) continue // PT_LOAD
                        val alinhamento = if (classe64) bb.getLong(p + 48) else bb.getInt(p + 28).toLong() and 0xffffffffL
                        menor = minOf(menor, alinhamento)
                    }
                    val texto = if (menor == Long.MAX_VALUE) "sem LOAD" else "0x${menor.toString(16)}"
                    if (classe64) {
                        libs64++
                        if (menor != Long.MAX_VALUE && menor < minimo) {
                            falhas += "${alvo.name}: ${entrada.name} (64 bits) com LOAD alinhado a $texto (< 0x4000)"
                        } else logger.lifecycle("  ok  ${alvo.name}: ${entrada.name} ($texto)")
                    } else logger.lifecycle("  --  ${alvo.name}: ${entrada.name} (32 bits, $texto; sem exigência)")
                }
            }
            if (libs64 == 0) falhas += "${alvo.name}: nenhuma .so de 64 bits (arm64-v8a é obrigatória na loja)"
            logger.lifecycle("${alvo.name}: $libsTotal .so verificadas, $libs64 de 64 bits")
        }
        if (falhas.isNotEmpty()) {
            throw GradleException("Alinhamento de 16 KB reprovado:\n" + falhas.joinToString("\n") { "  - $it" })
        }
    }
}

// Mantém os comandos históricos (`testDebugUnitTest`, `assembleDebug`, `assembleRelease`, `bundleRelease`) rodando os dois flavors (`gms` e `foss`)
// e garante que todo APK/AAB de release gerado passe pela verificação de 16 KB.
afterEvaluate {
    fun ensureAggregate(name: String, groupName: String, vararg targets: String) {
        if (tasks.findByName(name) == null) {
            tasks.register(name) {
                group = groupName
                dependsOn(targets.toList())
            }
        }
    }
    ensureAggregate("testDebugUnitTest", "verification", "testGmsDebugUnitTest", "testFossDebugUnitTest")
    ensureAggregate("assembleDebug", "build", "assembleGmsDebug", "assembleFossDebug")
    ensureAggregate("assembleRelease", "build", "assembleGmsRelease", "assembleFossRelease")
    ensureAggregate("bundleRelease", "build", "bundleGmsRelease", "bundleFossRelease")
    tasks.matching {
        it.name in setOf("assembleRelease", "assembleGmsRelease", "assembleFossRelease", "bundleRelease", "bundleGmsRelease", "bundleFossRelease")
    }.configureEach {
        finalizedBy(verificarAlinhamentoNativo)
    }

    // Empacota APKs/AABs de release junto do tarball do FFmpeg, script de build e instruções (LGPL-2.1-or-later).
    val pythonCmd = if (System.getProperty("os.name").lowercase().contains("win")) "python" else "python3"
    val empacotarScript = rootDir.resolve("../../tools/empacotar_release_android.py").canonicalFile
    tasks.register<Exec>("empacotarRelease") {
        group = "distribution"
        description = "Gera assembleRelease + bundleRelease e arquiva os APKs/AABs com o tarball e script do FFmpeg LGPL."
        dependsOn("assembleRelease", "bundleRelease")
        workingDir = rootDir.resolve("../..").canonicalFile
        val args = mutableListOf(pythonCmd, empacotarScript.absolutePath, "--pular-build")
        if (gradle.startParameter.isOffline) args += "--sem-rede"
        providers.gradleProperty("fonteFfmpeg").orNull?.let { args += listOf("--fonte-ffmpeg", it) }
        providers.gradleProperty("cacheFontes").orNull?.let { args += listOf("--cache-fontes", it) }
        commandLine(args)
    }
}