# R8 do release (ligado por `-Pminificar`; veja build.gradle.kts).
# Bindings UniFFI e JNA falam por reflexão/JNI: não podem ser renomeados nem removidos.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class uniffi.** { *; }
-dontwarn java.awt.**
# Pontes do WebView: o JavaScript chama pelo nome.
-keepclassmembers class * { @android.webkit.JavascriptInterface <methods>; }
-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**
# Extensão FFmpeg: o DefaultRenderersFactory a instancia por reflexão (construtor com Handler, listener e AudioSink);
# o AAR já traz as regras dos métodos nativos/JNI.
-keep class androidx.media3.decoder.ffmpeg.FfmpegAudioRenderer { <init>(android.os.Handler, androidx.media3.exoplayer.audio.AudioRendererEventListener, androidx.media3.exoplayer.audio.AudioSink); }
# Chromecast: o Play Services instancia o provedor de opcoes pelo nome (so o manifesto o referencia).
-keep class io.github.gustavohpinheiro.tarsio.cast.TarsioCastOptionsProvider { *; }
