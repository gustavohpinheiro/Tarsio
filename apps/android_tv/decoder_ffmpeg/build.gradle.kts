// Copyright (C) 2026 gustavohpinheiro
// SPDX-License-Identifier: GPL-3.0-or-later

import groovy.json.JsonSlurper
import java.security.MessageDigest

// Extensão `decoder_ffmpeg` do AndroidX Media3 (código Apache-2.0) ligada à biblioteca
// dinâmica `libffmpegJNI.so` compilada a partir do FFmpeg 6.0.1 em LGPL-2.1-or-later.

plugins {
    id("com.android.library")
}

val media3Version: String = providers.gradleProperty("tarsio.media3Version").get()
val ffmpegJniLibsDir = layout.buildDirectory.dir("generated/ffmpegJniLibs")
val pythonCmd = if (System.getProperty("os.name").lowercase().contains("win")) "python" else "python3"
val compilarFfmpegScript = rootDir.resolve("../../tools/compilar_ffmpeg_android.py").canonicalFile

android {
    namespace = "androidx.media3.decoder.ffmpeg"
    compileSdk = 35

    defaultConfig {
        minSdk = 23
        consumerProguardFiles("proguard-rules.txt")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets["main"].jniLibs.srcDir(ffmpegJniLibsDir)
}

androidComponents {
    beforeVariants { variantBuilder ->
        @Suppress("UnstableApiUsage")
        (variantBuilder as? com.android.build.api.variant.HasHostTestsBuilder)
            ?.hostTests?.get(com.android.build.api.variant.HostTestBuilder.UNIT_TEST_TYPE)
            ?.enable = false
    }
}

val verificarFontesMedia3 = tasks.register("verificarFontesMedia3") {
    group = "verification"
    description = "Confere que os fontes copiados de :decoder_ffmpeg correspondem a tarsio.media3Version."
    val manifesto = layout.projectDirectory.file("MEDIA3_SOURCE.json").asFile
    val projetoDir = layout.projectDirectory.asFile
    val esperada = media3Version
    inputs.file(manifesto)
    doLast {
        if (!manifesto.isFile) {
            throw GradleException("Manifesto de fontes Media3 ausente: $manifesto")
        }
        @Suppress("UNCHECKED_CAST")
        val parsed = JsonSlurper().parseText(manifesto.readText(Charsets.UTF_8)) as Map<String, Any?>
        val versaoCopiada = parsed["version"] as? String
        if (versaoCopiada != esperada) {
            throw GradleException(
                "Versão dos fontes copiados em :decoder_ffmpeg ($versaoCopiada) difere de tarsio.media3Version ($esperada) em gradle.properties. Atualize os fontes e MEDIA3_SOURCE.json."
            )
        }
        @Suppress("UNCHECKED_CAST")
        val arquivos = parsed["files"] as? Map<String, String> ?: emptyMap()
        if (arquivos.isEmpty()) {
            throw GradleException("MEDIA3_SOURCE.json sem lista de arquivos.")
        }
        for ((rel, shaEsperado) in arquivos) {
            val arq = projetoDir.resolve(rel)
            if (!arq.isFile) {
                throw GradleException("Fonte Media3 esperado ausente em :decoder_ffmpeg: $rel")
            }
            // Normaliza CRLF -> LF antes do SHA-256 para independência de core.autocrlf no Windows.
            val bytes = arq.readText(Charsets.UTF_8).replace("\r\n", "\n").toByteArray(Charsets.UTF_8)
            val digest = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
            if (digest != shaEsperado) {
                throw GradleException(
                    "Arquivo alterado em :decoder_ffmpeg ($rel): SHA-256 $digest != $shaEsperado (MEDIA3_SOURCE.json versão $versaoCopiada)."
                )
            }
        }
    }
}

val compilarFfmpegLgpl = tasks.register<Exec>("compilarFfmpegLgpl") {
    group = "ffmpeg"
    description = "Compila (ou reaproveita do cache) o FFmpeg LGPL e libffmpegJNI.so para as 4 ABIs."
    dependsOn(verificarFontesMedia3)
    workingDir = rootDir.resolve("../..").canonicalFile
    val args = mutableListOf(
        pythonCmd,
        compilarFfmpegScript.absolutePath,
        "--destino",
        ffmpegJniLibsDir.get().asFile.absolutePath,
    )
    if (gradle.startParameter.isOffline) {
        args += "--sem-rede"
    }
    commandLine(args)
    inputs.file(compilarFfmpegScript)
    inputs.file("src/main/jni/ffmpeg_jni.cc")
    outputs.dir(ffmpegJniLibsDir)
}

tasks.named("preBuild") {
    dependsOn(verificarFontesMedia3, compilarFfmpegLgpl)
}

dependencies {
    implementation("androidx.media3:media3-decoder:$media3Version")
    implementation("androidx.media3:media3-exoplayer:$media3Version")
    implementation("androidx.annotation:annotation:1.8.1")
    implementation("androidx.annotation:annotation-experimental:1.4.1")
    compileOnly("org.checkerframework:checker-qual:3.43.0")
    constraints {
        implementation("androidx.core:core:1.13.1")
        implementation("org.jetbrains.kotlin:kotlin-stdlib:2.0.21")
    }
}
