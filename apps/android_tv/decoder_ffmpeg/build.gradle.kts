// Copyright (C) 2026 gustavohpinheiro
// SPDX-License-Identifier: GPL-3.0-or-later

// Extensão `decoder_ffmpeg` do AndroidX Media3 1.5.1 (código Apache-2.0) ligada à biblioteca
// dinâmica `libffmpegJNI.so` compilada a partir do FFmpeg 6.0.1 em LGPL-2.1-or-later.

plugins {
    id("com.android.library")
}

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

val compilarFfmpegLgpl = tasks.register<Exec>("compilarFfmpegLgpl") {
    group = "ffmpeg"
    description = "Compila (ou reaproveita do cache) o FFmpeg LGPL e libffmpegJNI.so para as 4 ABIs."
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
    dependsOn(compilarFfmpegLgpl)
}

dependencies {
    val media3 = "1.5.1"
    implementation("androidx.media3:media3-decoder:$media3")
    implementation("androidx.media3:media3-exoplayer:$media3")
    implementation("androidx.annotation:annotation:1.8.1")
    implementation("androidx.annotation:annotation-experimental:1.4.1")
    compileOnly("org.checkerframework:checker-qual:3.43.0")
    constraints {
        implementation("androidx.core:core:1.13.1")
        implementation("org.jetbrains.kotlin:kotlin-stdlib:2.0.21")
    }
}
