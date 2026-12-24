# The code is public, so hiding names gains little, and crash reports stay readable.
-dontobfuscate

# JNA and the generated bindings find each other's classes, fields and methods by name, and
# the Rust library calls back into them.
-keep class com.sun.jna.** { *; }
-keep class uniffi.** { *; }
# Desktop parts of JNA.
-dontwarn java.awt.**
