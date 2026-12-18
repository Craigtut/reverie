# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile
# Looked up through reflection by the torch plugin.
-keep class app.tauri.barcodescanner.BarcodeScannerPlugin {
    public static androidx.camera.core.Camera getActiveCamera();
}

# ML Kit creates its component registrars by reflection. Its own rule keeps the
# classes only, and R8 in AGP 9 no longer keeps the default constructor with
# them. Without it the first camera frame crashes a release build.
-keep class * implements com.google.firebase.components.ComponentRegistrar {
    <init>();
}
